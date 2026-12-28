//! Component trait and related types.
//!
//! Components are the primary building blocks of Yav applications. Each
//! component implements the [`Component`] trait to produce a [`Node`] tree.

use crate::node::Node;
use std::collections::BTreeSet;

/// A renderable component that produces a virtual DOM [`Node`].
///
/// Components are typically used with the `#[component]` attribute macro
/// and the `rsx!` macro, but can also be implemented manually.
///
/// # Example
/// ```
/// use yav_core::{Component, Node, Element};
///
/// struct Greeting {
///     name: String,
/// }
///
/// impl Component for Greeting {
///     fn render(&self) -> Node {
///         Node::Element(
///             Element::new("p")
///                 .child(Node::text(format!("Hello, {}!", self.name)))
///         )
///     }
/// }
///
/// let greeting = Greeting { name: "World".into() };
/// let node = greeting.render();
/// assert_eq!(yav_core::render_to_string(&node), "<p>Hello, World!</p>");
/// ```
pub trait Component {
    /// Render this component into a [`Node`] tree.
    fn render(&self) -> Node;
}

/// Structured robots directives for search engine crawlers (`<meta name="robots" ...>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RobotsMeta {
    /// Allow indexing of this page (`true` -> `index`, `false` -> `noindex`).
    pub index: bool,
    /// Allow crawlers to follow links on this page (`true` -> `follow`, `false` -> `nofollow`).
    pub follow: bool,
    /// Prevent search engines from caching this page (`noarchive`).
    pub noarchive: bool,
    /// Prevent snippets in search results (`nosnippet`).
    pub nosnippet: bool,
    /// Prevent indexing images on this page (`noimageindex`).
    pub noimageindex: bool,
    /// Maximum text snippet length (`max-snippet:<N>`).
    pub max_snippet: Option<i32>,
    /// Maximum image preview size (`"none"`, `"standard"`, `"large"`).
    pub max_image_preview: Option<String>,
    /// Maximum video preview duration in seconds (`max-video-preview:<N>`).
    pub max_video_preview: Option<i32>,
    /// Optional Googlebot-specific directive override (`<meta name="googlebot" ...>`).
    pub googlebot: Option<Box<RobotsMeta>>,
}

impl Default for RobotsMeta {
    fn default() -> Self {
        Self::index_follow()
    }
}

impl RobotsMeta {
    /// Standard indexable, followable policy with generous previews for rich snippets.
    #[must_use]
    pub fn index_follow() -> Self {
        Self {
            index: true,
            follow: true,
            noarchive: false,
            nosnippet: false,
            noimageindex: false,
            max_snippet: Some(-1),
            max_image_preview: Some("large".to_string()),
            max_video_preview: Some(-1),
            googlebot: None,
        }
    }

    /// Prevent search engines from indexing this page (`noindex, nofollow`).
    #[must_use]
    pub fn noindex() -> Self {
        Self {
            index: false,
            follow: false,
            noarchive: false,
            nosnippet: false,
            noimageindex: false,
            max_snippet: None,
            max_image_preview: None,
            max_video_preview: None,
            googlebot: None,
        }
    }

    /// Prevent indexing while allowing link following (`noindex, follow`).
    #[must_use]
    pub fn noindex_follow() -> Self {
        let mut r = Self::noindex();
        r.follow = true;
        r
    }

    /// Toggle `noarchive`.
    #[must_use]
    pub fn noarchive(mut self) -> Self {
        self.noarchive = true;
        self
    }

    /// Toggle `nosnippet`.
    #[must_use]
    pub fn nosnippet(mut self) -> Self {
        self.nosnippet = true;
        self
    }

    /// Toggle `noimageindex`.
    #[must_use]
    pub fn noimageindex(mut self) -> Self {
        self.noimageindex = true;
        self
    }

    /// Set `max-snippet:<n>`.
    #[must_use]
    pub fn max_snippet(mut self, n: i32) -> Self {
        self.max_snippet = Some(n);
        self
    }

    /// Set `max-image-preview:<mode>` (`"none"`, `"standard"`, `"large"`).
    #[must_use]
    pub fn max_image_preview(mut self, mode: impl Into<String>) -> Self {
        self.max_image_preview = Some(mode.into());
        self
    }

    /// Set `max-video-preview:<seconds>`.
    #[must_use]
    pub fn max_video_preview(mut self, seconds: i32) -> Self {
        self.max_video_preview = Some(seconds);
        self
    }

    /// Override directives specifically for Googlebot.
    #[must_use]
    pub fn googlebot(mut self, bot: RobotsMeta) -> Self {
        self.googlebot = Some(Box::new(bot));
        self
    }

    /// Format the directive list (e.g. `"index, follow, max-snippet:-1, max-image-preview:large"`).
    #[must_use]
    pub fn to_directive_string(&self) -> String {
        let mut parts = vec![
            if self.index { "index" } else { "noindex" }.to_string(),
            if self.follow { "follow" } else { "nofollow" }.to_string(),
        ];
        if self.noarchive {
            parts.push("noarchive".to_string());
        }
        if self.nosnippet {
            parts.push("nosnippet".to_string());
        }
        if self.noimageindex {
            parts.push("noimageindex".to_string());
        }
        if let Some(ms) = self.max_snippet {
            parts.push(format!("max-snippet:{ms}"));
        }
        if let Some(ref mip) = self.max_image_preview {
            parts.push(format!("max-image-preview:{mip}"));
        }
        if let Some(mvp) = self.max_video_preview {
            parts.push(format!("max-video-preview:{mvp}"));
        }
        parts.join(", ")
    }
}

/// OpenGraph article metadata (`og:type="article"`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArticleMeta {
    pub published_time: Option<String>,
    pub modified_time: Option<String>,
    pub expiration_time: Option<String>,
    pub authors: Vec<String>,
    pub section: Option<String>,
    pub tags: Vec<String>,
}

impl ArticleMeta {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn published_time(mut self, iso: impl Into<String>) -> Self {
        self.published_time = Some(iso.into());
        self
    }

    #[must_use]
    pub fn modified_time(mut self, iso: impl Into<String>) -> Self {
        self.modified_time = Some(iso.into());
        self
    }

    #[must_use]
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.authors.push(author.into());
        self
    }

    #[must_use]
    pub fn section(mut self, section: impl Into<String>) -> Self {
        self.section = Some(section.into());
        self
    }

    #[must_use]
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }
}

/// Type-safe Schema.org JSON-LD builder for rich search engine snippets.
#[derive(Debug, Clone)]
pub struct JsonLd(serde_json::Value);

impl JsonLd {
    /// Wrap an arbitrary Schema.org JSON object.
    #[must_use]
    pub fn custom(value: serde_json::Value) -> Self {
        Self(value)
    }

    /// Build a Schema.org `Organization` graph node.
    #[must_use]
    pub fn organization(name: &str, url: &str, logo: Option<&str>) -> Self {
        let mut obj = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "Organization",
            "name": name,
            "url": url,
        });
        if let Some(l) = logo {
            obj["logo"] = serde_json::Value::String(l.to_string());
        }
        Self(obj)
    }

    /// Build a Schema.org `WebSite` graph node with optional Sitelinks `SearchAction`.
    #[must_use]
    pub fn website(name: &str, url: &str, search_url_template: Option<&str>) -> Self {
        let mut obj = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "WebSite",
            "name": name,
            "url": url,
        });
        if let Some(tpl) = search_url_template {
            obj["potentialAction"] = serde_json::json!({
                "@type": "SearchAction",
                "target": tpl,
                "query-input": "required name=search_term_string"
            });
        }
        Self(obj)
    }

    /// Build a Schema.org `WebPage` graph node.
    #[must_use]
    pub fn webpage(name: &str, url: &str, description: Option<&str>) -> Self {
        let mut obj = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "WebPage",
            "name": name,
            "url": url,
        });
        if let Some(d) = description {
            obj["description"] = serde_json::Value::String(d.to_string());
        }
        Self(obj)
    }

    /// Build a Schema.org `Article` (or `BlogPosting`) graph node.
    #[must_use]
    pub fn article(
        headline: &str,
        description: Option<&str>,
        url: &str,
        author_name: Option<&str>,
        date_published: Option<&str>,
        image: Option<&str>,
    ) -> Self {
        let mut obj = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "Article",
            "headline": headline,
            "mainEntityOfPage": {
                "@type": "WebPage",
                "@id": url
            }
        });
        if let Some(d) = description {
            obj["description"] = serde_json::Value::String(d.to_string());
        }
        if let Some(a) = author_name {
            obj["author"] = serde_json::json!({
                "@type": "Person",
                "name": a
            });
        }
        if let Some(dp) = date_published {
            obj["datePublished"] = serde_json::Value::String(dp.to_string());
        }
        if let Some(img) = image {
            obj["image"] = serde_json::Value::String(img.to_string());
        }
        Self(obj)
    }

    /// Build a Schema.org `BreadcrumbList` from `(name, absolute_url)` pairs.
    #[must_use]
    pub fn breadcrumbs(items: &[(&str, &str)]) -> Self {
        let list: Vec<serde_json::Value> = items
            .iter()
            .enumerate()
            .map(|(idx, (name, url))| {
                serde_json::json!({
                    "@type": "ListItem",
                    "position": idx + 1,
                    "name": name,
                    "item": url,
                })
            })
            .collect();
        Self(serde_json::json!({
            "@context": "https://schema.org",
            "@type": "BreadcrumbList",
            "itemListElement": list,
        }))
    }

    /// Build a Schema.org `FAQPage` from `(question, answer)` pairs.
    #[must_use]
    pub fn faq(qa_pairs: &[(&str, &str)]) -> Self {
        let entities: Vec<serde_json::Value> = qa_pairs
            .iter()
            .map(|(q, a)| {
                serde_json::json!({
                    "@type": "Question",
                    "name": q,
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": a,
                    }
                })
            })
            .collect();
        Self(serde_json::json!({
            "@context": "https://schema.org",
            "@type": "FAQPage",
            "mainEntity": entities,
        }))
    }

    /// Build a Schema.org `SoftwareApplication` graph node.
    #[must_use]
    pub fn software_app(
        name: &str,
        category: &str,
        operating_system: &str,
        url: Option<&str>,
    ) -> Self {
        let mut obj = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "SoftwareApplication",
            "name": name,
            "applicationCategory": category,
            "operatingSystem": operating_system,
        });
        if let Some(u) = url {
            obj["url"] = serde_json::Value::String(u.to_string());
        }
        Self(obj)
    }

    /// Serialize the JSON-LD object cleanly.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Apply an optional title template (e.g. `"%s | Acme"`), avoiding double suffixing.
#[must_use]
pub fn apply_title_template(raw_title: &str, template: Option<&str>) -> String {
    let Some(tpl) = template else {
        return raw_title.to_string();
    };
    let trimmed = raw_title.trim();
    if trimmed.is_empty() {
        return tpl.replace("%s", "").trim().to_string();
    }
    if let Some((_, suffix)) = tpl.split_once("%s") {
        let suffix_trimmed = suffix.trim();
        if !suffix_trimmed.is_empty() && trimmed.ends_with(suffix_trimmed) {
            return raw_title.to_string();
        }
        return tpl.replace("%s", trimmed);
    }
    raw_title.to_string()
}

fn escape_json_ld_inline(ld: &str) -> String {
    let mut safe_ld = String::with_capacity(ld.len());
    for ch in ld.chars() {
        match ch {
            '<' => safe_ld.push_str("\\u003c"),
            '>' => safe_ld.push_str("\\u003e"),
            '&' => safe_ld.push_str("\\u0026"),
            '\u{2028}' => safe_ld.push_str("\\u2028"),
            '\u{2029}' => safe_ld.push_str("\\u2029"),
            _ => safe_ld.push(ch),
        }
    }
    safe_ld
}

/// Metadata for a page component, used by the router, SEO engine, and document shell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageMeta {
    /// Page title for the `<title>` tag.
    pub title: Option<String>,
    /// Optional title template (e.g. `"%s — My Site"`).
    pub title_template: Option<String>,
    /// Meta description `<meta name="description" ...>`.
    pub description: Option<String>,
    /// Meta keywords `<meta name="keywords" ...>`.
    pub keywords: Vec<String>,
    /// Page authors `<meta name="author" ...>`.
    pub authors: Vec<String>,
    /// Content creator `<meta name="creator" ...>`.
    pub creator: Option<String>,
    /// Publisher name `<meta name="publisher" ...>`.
    pub publisher: Option<String>,
    /// Robots directives (`<meta name="robots" ...>`).
    pub robots: Option<RobotsMeta>,
    /// Canonical URL `<link rel="canonical" ...>`.
    pub canonical_url: Option<String>,
    /// Alternate language URLs (`(lang, href)` for `<link rel="alternate" hreflang="..." />`).
    pub alternate_languages: Vec<(String, String)>,
    /// Optional RSS/Atom feed link (`<link rel="alternate" type="application/rss+xml" ...>`).
    pub rss_feed: Option<String>,
    /// Favicon URL `<link rel="icon" ...>`.
    pub favicon: Option<String>,
    /// Apple touch icon URL `<link rel="apple-touch-icon" ...>`.
    pub apple_touch_icon: Option<String>,
    /// Web app manifest URL `<link rel="manifest" ...>`.
    pub manifest: Option<String>,
    /// Theme color `<meta name="theme-color" ...>`.
    pub theme_color: Option<String>,
    /// OpenGraph canonical URL `<meta property="og:url" ...>`.
    pub og_url: Option<String>,
    /// OpenGraph site name `<meta property="og:site_name" ...>`.
    pub og_site_name: Option<String>,
    /// OpenGraph locale `<meta property="og:locale" ...>`.
    pub og_locale: Option<String>,
    /// OpenGraph title `<meta property="og:title" ...>`.
    pub og_title: Option<String>,
    /// OpenGraph description `<meta property="og:description" ...>`.
    pub og_description: Option<String>,
    /// OpenGraph image URL `<meta property="og:image" ...>`.
    pub og_image: Option<String>,
    /// OpenGraph image alt text `<meta property="og:image:alt" ...>`.
    pub og_image_alt: Option<String>,
    /// OpenGraph image width `<meta property="og:image:width" ...>`.
    pub og_image_width: Option<u32>,
    /// OpenGraph image height `<meta property="og:image:height" ...>`.
    pub og_image_height: Option<u32>,
    /// OpenGraph type `<meta property="og:type" ...>` (default: "website").
    pub og_type: Option<String>,
    /// OpenGraph article properties when `og:type == "article"`.
    pub article: Option<ArticleMeta>,
    /// Twitter card type `<meta name="twitter:card" ...>` (e.g. "summary_large_image").
    pub twitter_card: Option<String>,
    /// Twitter title `<meta name="twitter:title" ...>`.
    pub twitter_title: Option<String>,
    /// Twitter description `<meta name="twitter:description" ...>`.
    pub twitter_description: Option<String>,
    /// Twitter image `<meta name="twitter:image" ...>`.
    pub twitter_image: Option<String>,
    /// Twitter image alt `<meta name="twitter:image:alt" ...>`.
    pub twitter_image_alt: Option<String>,
    /// Twitter site handle `<meta name="twitter:site" ...>`.
    pub twitter_site: Option<String>,
    /// Twitter creator handle `<meta name="twitter:creator" ...>`.
    pub twitter_creator: Option<String>,
    /// Google Search Console verification token.
    pub verification_google: Option<String>,
    /// Bing Webmaster verification token.
    pub verification_bing: Option<String>,
    /// Primary JSON-LD structured data string `<script type="application/ld+json">`.
    pub json_ld: Option<String>,
    /// Additional JSON-LD structured data blocks.
    pub json_ld_blocks: Vec<String>,
    /// Additional CSS file paths to include.
    pub css: Vec<String>,
    /// Additional script paths to include.
    pub scripts: Vec<String>,
    /// HTTP status code override (default 200).
    pub status: Option<u16>,
}

impl PageMeta {
    /// Create a new `PageMeta` with default values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set page title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set title template (e.g. `"%s — Brand"`).
    #[must_use]
    pub fn title_template(mut self, template: impl Into<String>) -> Self {
        self.title_template = Some(template.into());
        self
    }

    /// Set meta description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set keywords for `<meta name="keywords" ...>`.
    #[must_use]
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords.extend(keywords.into_iter().map(Into::into));
        self
    }

    /// Add an author `<meta name="author" ...>`.
    #[must_use]
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.authors.push(author.into());
        self
    }

    /// Set `<meta name="creator" ...>`.
    #[must_use]
    pub fn creator(mut self, creator: impl Into<String>) -> Self {
        self.creator = Some(creator.into());
        self
    }

    /// Set `<meta name="publisher" ...>`.
    #[must_use]
    pub fn publisher(mut self, publisher: impl Into<String>) -> Self {
        self.publisher = Some(publisher.into());
        self
    }

    /// Set structured robots directives.
    #[must_use]
    pub fn robots(mut self, robots: RobotsMeta) -> Self {
        self.robots = Some(robots);
        self
    }

    /// Convenience helper marking this page `noindex, nofollow`.
    #[must_use]
    pub fn noindex(mut self) -> Self {
        self.robots = Some(RobotsMeta::noindex());
        self
    }

    /// Set canonical URL.
    #[must_use]
    pub fn canonical(mut self, url: impl Into<String>) -> Self {
        self.canonical_url = Some(url.into());
        self
    }

    /// Add an alternate language `<link rel="alternate" hreflang="..." href="..." />`.
    #[must_use]
    pub fn hreflang(mut self, lang: impl Into<String>, href: impl Into<String>) -> Self {
        self.alternate_languages.push((lang.into(), href.into()));
        self
    }

    /// Set RSS feed alternate link.
    #[must_use]
    pub fn rss(mut self, url: impl Into<String>) -> Self {
        self.rss_feed = Some(url.into());
        self
    }

    /// Set favicon URL.
    #[must_use]
    pub fn favicon(mut self, url: impl Into<String>) -> Self {
        self.favicon = Some(url.into());
        self
    }

    /// Set Apple touch icon URL.
    #[must_use]
    pub fn apple_touch_icon(mut self, url: impl Into<String>) -> Self {
        self.apple_touch_icon = Some(url.into());
        self
    }

    /// Set web manifest URL.
    #[must_use]
    pub fn manifest(mut self, url: impl Into<String>) -> Self {
        self.manifest = Some(url.into());
        self
    }

    /// Set browser theme color.
    #[must_use]
    pub fn theme_color(mut self, color: impl Into<String>) -> Self {
        self.theme_color = Some(color.into());
        self
    }

    /// Set OpenGraph URL.
    #[must_use]
    pub fn og_url(mut self, url: impl Into<String>) -> Self {
        self.og_url = Some(url.into());
        self
    }

    /// Set OpenGraph site name.
    #[must_use]
    pub fn og_site_name(mut self, name: impl Into<String>) -> Self {
        self.og_site_name = Some(name.into());
        self
    }

    /// Set OpenGraph locale (e.g. `"en_US"`, `"fr_FR"`).
    #[must_use]
    pub fn og_locale(mut self, locale: impl Into<String>) -> Self {
        self.og_locale = Some(locale.into());
        self
    }

    /// Set OpenGraph metadata.
    #[must_use]
    pub fn open_graph(
        mut self,
        title: impl Into<String>,
        description: impl Into<String>,
        image: impl Into<String>,
    ) -> Self {
        self.og_title = Some(title.into());
        self.og_description = Some(description.into());
        self.og_image = Some(image.into());
        if self.og_type.is_none() {
            self.og_type = Some("website".to_string());
        }
        self
    }

    /// Set OpenGraph image dimensions and alt text.
    #[must_use]
    pub fn og_image_meta(
        mut self,
        alt: impl Into<String>,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Self {
        self.og_image_alt = Some(alt.into());
        self.og_image_width = width;
        self.og_image_height = height;
        self
    }

    /// Set OpenGraph article metadata and mark `og:type = "article"`.
    #[must_use]
    pub fn article(mut self, article: ArticleMeta) -> Self {
        self.og_type = Some("article".to_string());
        self.article = Some(article);
        self
    }

    /// Set Twitter card type (e.g. `"summary_large_image"`).
    #[must_use]
    pub fn twitter_card(mut self, card_type: impl Into<String>) -> Self {
        self.twitter_card = Some(card_type.into());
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

    /// Set Google Search Console site verification token.
    #[must_use]
    pub fn verification_google(mut self, token: impl Into<String>) -> Self {
        self.verification_google = Some(token.into());
        self
    }

    /// Set Bing Webmaster verification token.
    #[must_use]
    pub fn verification_bing(mut self, token: impl Into<String>) -> Self {
        self.verification_bing = Some(token.into());
        self
    }

    /// Set JSON-LD structured data (Schema.org).
    #[must_use]
    pub fn json_ld(mut self, json: impl Into<String>) -> Self {
        self.json_ld = Some(json.into());
        self
    }

    /// Append a typed [`JsonLd`] structured data block.
    #[must_use]
    pub fn add_json_ld(mut self, ld: &JsonLd) -> Self {
        self.json_ld_blocks.push(ld.to_json_string());
        self
    }

    /// Add a CSS stylesheet path (deduplicated).
    #[must_use]
    pub fn css(mut self, path: impl Into<String>) -> Self {
        let p = path.into();
        if !self.css.contains(&p) {
            self.css.push(p);
        }
        self
    }

    /// Add a JavaScript script path.
    #[must_use]
    pub fn script(mut self, path: impl Into<String>) -> Self {
        self.scripts.push(path.into());
        self
    }

    /// Set HTTP status code override.
    #[must_use]
    pub fn status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    /// Effective formatted title after applying optional `title_template`.
    #[must_use]
    pub fn effective_title(&self) -> Option<String> {
        self.title
            .as_deref()
            .map(|t| apply_title_template(t, self.title_template.as_deref()))
    }

    /// Render all meta tags, canonical link, alternates, favicon, OpenGraph, Twitter, and JSON-LD.
    pub fn render_head_tags(&self) -> String {
        let mut out = String::new();

        if let Some(ref desc) = self.description {
            out.push_str(&format!(
                r#"<meta name="description" content="{}" />"#,
                crate::escape::escape_attribute(desc)
            ));
        }

        if !self.keywords.is_empty() {
            let joined = self.keywords.join(", ");
            out.push_str(&format!(
                r#"<meta name="keywords" content="{}" />"#,
                crate::escape::escape_attribute(&joined)
            ));
        }

        for author in &self.authors {
            out.push_str(&format!(
                r#"<meta name="author" content="{}" />"#,
                crate::escape::escape_attribute(author)
            ));
        }

        if let Some(ref creator) = self.creator {
            out.push_str(&format!(
                r#"<meta name="creator" content="{}" />"#,
                crate::escape::escape_attribute(creator)
            ));
        }

        if let Some(ref publisher) = self.publisher {
            out.push_str(&format!(
                r#"<meta name="publisher" content="{}" />"#,
                crate::escape::escape_attribute(publisher)
            ));
        }

        if let Some(ref robots) = self.robots {
            out.push_str(&format!(
                r#"<meta name="robots" content="{}" />"#,
                crate::escape::escape_attribute(&robots.to_directive_string())
            ));
            if let Some(ref gbot) = robots.googlebot {
                out.push_str(&format!(
                    r#"<meta name="googlebot" content="{}" />"#,
                    crate::escape::escape_attribute(&gbot.to_directive_string())
                ));
            }
        }

        if let Some(ref canon) = self.canonical_url {
            if let Some(safe_canon) = crate::escape::escape_url(canon) {
                out.push_str(&format!(r#"<link rel="canonical" href="{safe_canon}" />"#));
            }
        }

        for (lang, href) in &self.alternate_languages {
            if let Some(safe_href) = crate::escape::escape_url(href) {
                out.push_str(&format!(
                    r#"<link rel="alternate" hreflang="{}" href="{safe_href}" />"#,
                    crate::escape::escape_attribute(lang)
                ));
            }
        }

        if let Some(ref rss) = self.rss_feed {
            if let Some(safe_rss) = crate::escape::escape_url(rss) {
                out.push_str(&format!(
                    r#"<link rel="alternate" type="application/rss+xml" href="{safe_rss}" />"#
                ));
            }
        }

        if let Some(ref fav) = self.favicon {
            if let Some(safe_fav) = crate::escape::escape_url(fav) {
                let mime = if safe_fav.ends_with(".svg") {
                    r#" type="image/svg+xml""#
                } else {
                    ""
                };
                out.push_str(&format!(r#"<link rel="icon"{mime} href="{safe_fav}" />"#));
            }
        }

        if let Some(ref touch) = self.apple_touch_icon {
            if let Some(safe_touch) = crate::escape::escape_url(touch) {
                out.push_str(&format!(
                    r#"<link rel="apple-touch-icon" href="{safe_touch}" />"#
                ));
            }
        }

        if let Some(ref man) = self.manifest {
            if let Some(safe_man) = crate::escape::escape_url(man) {
                out.push_str(&format!(r#"<link rel="manifest" href="{safe_man}" />"#));
            }
        }

        if let Some(ref tc) = self.theme_color {
            out.push_str(&format!(
                r#"<meta name="theme-color" content="{}" />"#,
                crate::escape::escape_attribute(tc)
            ));
        }

        // OpenGraph
        let eff_og_url = self.og_url.as_ref().or(self.canonical_url.as_ref());
        if let Some(og_u) = eff_og_url {
            if let Some(safe_u) = crate::escape::escape_url(og_u) {
                out.push_str(&format!(r#"<meta property="og:url" content="{safe_u}" />"#));
            }
        }
        if let Some(ref og_sn) = self.og_site_name {
            out.push_str(&format!(
                r#"<meta property="og:site_name" content="{}" />"#,
                crate::escape::escape_attribute(og_sn)
            ));
        }
        if let Some(ref og_loc) = self.og_locale {
            out.push_str(&format!(
                r#"<meta property="og:locale" content="{}" />"#,
                crate::escape::escape_attribute(og_loc)
            ));
        }
        if let Some(ref og_t) = self.og_title {
            out.push_str(&format!(
                r#"<meta property="og:title" content="{}" />"#,
                crate::escape::escape_attribute(og_t)
            ));
        }
        if let Some(ref og_d) = self.og_description {
            out.push_str(&format!(
                r#"<meta property="og:description" content="{}" />"#,
                crate::escape::escape_attribute(og_d)
            ));
        }
        if let Some(ref og_img) = self.og_image {
            if let Some(safe_img) = crate::escape::escape_url(og_img) {
                out.push_str(&format!(
                    r#"<meta property="og:image" content="{safe_img}" />"#
                ));
            }
        }
        if let Some(ref alt) = self.og_image_alt {
            out.push_str(&format!(
                r#"<meta property="og:image:alt" content="{}" />"#,
                crate::escape::escape_attribute(alt)
            ));
        }
        if let Some(w) = self.og_image_width {
            out.push_str(&format!(
                r#"<meta property="og:image:width" content="{w}" />"#
            ));
        }
        if let Some(h) = self.og_image_height {
            out.push_str(&format!(
                r#"<meta property="og:image:height" content="{h}" />"#
            ));
        }
        if let Some(ref og_typ) = self.og_type {
            out.push_str(&format!(
                r#"<meta property="og:type" content="{}" />"#,
                crate::escape::escape_attribute(og_typ)
            ));
        }

        if let Some(ref art) = self.article {
            if let Some(ref pt) = art.published_time {
                out.push_str(&format!(
                    r#"<meta property="article:published_time" content="{}" />"#,
                    crate::escape::escape_attribute(pt)
                ));
            }
            if let Some(ref mt) = art.modified_time {
                out.push_str(&format!(
                    r#"<meta property="article:modified_time" content="{}" />"#,
                    crate::escape::escape_attribute(mt)
                ));
            }
            if let Some(ref sec) = art.section {
                out.push_str(&format!(
                    r#"<meta property="article:section" content="{}" />"#,
                    crate::escape::escape_attribute(sec)
                ));
            }
            for a in &art.authors {
                out.push_str(&format!(
                    r#"<meta property="article:author" content="{}" />"#,
                    crate::escape::escape_attribute(a)
                ));
            }
            for tag in &art.tags {
                out.push_str(&format!(
                    r#"<meta property="article:tag" content="{}" />"#,
                    crate::escape::escape_attribute(tag)
                ));
            }
        }

        // Twitter Card
        if let Some(ref tw) = self.twitter_card {
            out.push_str(&format!(
                r#"<meta name="twitter:card" content="{}" />"#,
                crate::escape::escape_attribute(tw)
            ));
        }
        if let Some(ref tw_s) = self.twitter_site {
            out.push_str(&format!(
                r#"<meta name="twitter:site" content="{}" />"#,
                crate::escape::escape_attribute(tw_s)
            ));
        }
        if let Some(ref tw_c) = self.twitter_creator {
            out.push_str(&format!(
                r#"<meta name="twitter:creator" content="{}" />"#,
                crate::escape::escape_attribute(tw_c)
            ));
        }
        if let Some(tw_t) = self.twitter_title.as_ref().or(self.og_title.as_ref()) {
            if self.twitter_card.is_some() || self.twitter_title.is_some() {
                out.push_str(&format!(
                    r#"<meta name="twitter:title" content="{}" />"#,
                    crate::escape::escape_attribute(tw_t)
                ));
            }
        }
        if let Some(tw_d) = self
            .twitter_description
            .as_ref()
            .or(self.og_description.as_ref())
        {
            if self.twitter_card.is_some() || self.twitter_description.is_some() {
                out.push_str(&format!(
                    r#"<meta name="twitter:description" content="{}" />"#,
                    crate::escape::escape_attribute(tw_d)
                ));
            }
        }
        if let Some(tw_i) = self.twitter_image.as_ref().or(self.og_image.as_ref()) {
            if self.twitter_card.is_some() || self.twitter_image.is_some() {
                if let Some(safe_tw_i) = crate::escape::escape_url(tw_i) {
                    out.push_str(&format!(
                        r#"<meta name="twitter:image" content="{safe_tw_i}" />"#
                    ));
                }
            }
        }
        if let Some(ref tw_alt) = self.twitter_image_alt {
            out.push_str(&format!(
                r#"<meta name="twitter:image:alt" content="{}" />"#,
                crate::escape::escape_attribute(tw_alt)
            ));
        }

        // Webmaster verification
        if let Some(ref vg) = self.verification_google {
            out.push_str(&format!(
                r#"<meta name="google-site-verification" content="{}" />"#,
                crate::escape::escape_attribute(vg)
            ));
        }
        if let Some(ref vb) = self.verification_bing {
            out.push_str(&format!(
                r#"<meta name="msvalidate.01" content="{}" />"#,
                crate::escape::escape_attribute(vb)
            ));
        }

        // JSON-LD: encode `<`, `>`, `&` and JS line separators as JSON unicode
        // escapes so a caller-supplied `</script>` cannot close the element.
        let mut seen_ld = BTreeSet::new();
        for ld in self.json_ld.iter().chain(self.json_ld_blocks.iter()) {
            let safe_ld = escape_json_ld_inline(ld);
            if seen_ld.insert(safe_ld.clone()) {
                out.push_str(&format!(
                    r#"<script type="application/ld+json">{safe_ld}</script>"#
                ));
            }
        }

        out
    }
}

/// An entry in a sitemap.xml document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SitemapEntry {
    /// URL location of the page.
    pub loc: String,
    /// Last modification date (YYYY-MM-DD).
    pub lastmod: Option<String>,
    /// Expected change frequency ("always", "hourly", "daily", "weekly", "monthly", "yearly").
    pub changefreq: Option<String>,
    /// Priority relative to other URLs (0.0 to 1.0).
    pub priority: Option<f32>,
}

/// Sitemap XML generator for SEO crawlers.
#[derive(Debug, Clone, Default)]
pub struct Sitemap {
    entries: Vec<SitemapEntry>,
}

impl Sitemap {
    /// Create a new empty sitemap.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a simple URL to the sitemap.
    #[must_use]
    pub fn add_url(mut self, loc: impl Into<String>) -> Self {
        self.entries.push(SitemapEntry {
            loc: loc.into(),
            ..Default::default()
        });
        self
    }

    /// Add an entry with full metadata.
    #[must_use]
    pub fn add_entry(mut self, entry: SitemapEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Render the sitemap into XML format.
    pub fn to_xml(&self) -> String {
        let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
        xml.push('\n');
        xml.push_str(r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">"#);
        xml.push('\n');
        for e in &self.entries {
            xml.push_str("  <url>\n");
            xml.push_str(&format!(
                "    <loc>{}</loc>\n",
                crate::escape::escape_html(&e.loc)
            ));
            if let Some(ref lm) = e.lastmod {
                xml.push_str(&format!(
                    "    <lastmod>{}</lastmod>\n",
                    crate::escape::escape_html(lm)
                ));
            }
            if let Some(ref cf) = e.changefreq {
                xml.push_str(&format!(
                    "    <changefreq>{}</changefreq>\n",
                    crate::escape::escape_html(cf)
                ));
            }
            if let Some(p) = e.priority {
                xml.push_str(&format!("    <priority>{:.1}</priority>\n", p));
            }
            xml.push_str("  </url>\n");
        }
        xml.push_str("</urlset>");
        xml
    }
}

/// Robots.txt generator for search engines.
#[derive(Debug, Clone)]
pub struct RobotsTxt {
    user_agent: String,
    disallow: Vec<String>,
    allow: Vec<String>,
    sitemap: Option<String>,
}

impl Default for RobotsTxt {
    fn default() -> Self {
        Self {
            user_agent: "*".to_string(),
            disallow: Vec::new(),
            allow: vec!["/".to_string()],
            sitemap: None,
        }
    }
}

impl RobotsTxt {
    /// Create a new robots.txt allowing all crawlers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Disallow paths.
    #[must_use]
    pub fn disallow(mut self, path: impl Into<String>) -> Self {
        self.disallow.push(path.into());
        self
    }

    /// Set sitemap URL.
    #[must_use]
    pub fn sitemap(mut self, url: impl Into<String>) -> Self {
        self.sitemap = Some(url.into());
        self
    }

    /// Render to robots.txt format (stripping CR/LF to prevent directive injection).
    pub fn to_txt(&self) -> String {
        let sanitize_line =
            |s: &str| -> String { s.chars().filter(|&c| c != '\r' && c != '\n').collect() };
        let mut txt = format!("User-agent: {}\n", sanitize_line(&self.user_agent));
        for a in &self.allow {
            txt.push_str(&format!("Allow: {}\n", sanitize_line(a)));
        }
        for d in &self.disallow {
            txt.push_str(&format!("Disallow: {}\n", sanitize_line(d)));
        }
        if let Some(ref sm) = self.sitemap {
            txt.push_str(&format!("Sitemap: {}\n", sanitize_line(sm)));
        }
        txt
    }
}

/// A layout component that wraps page content.
///
/// Layouts receive the child content as a [`Node`] and wrap it with
/// shared UI elements (navigation, footer, etc.).
pub trait Layout {
    /// Render the layout wrapping the given child content.
    fn render_with(&self, children: Node) -> Node;
}

/// Children container for components that accept child nodes.
#[derive(Debug, Clone, Default)]
pub struct Children {
    nodes: Vec<Node>,
}

impl Children {
    /// Create an empty children container.
    pub fn new() -> Self {
        Children { nodes: Vec::new() }
    }

    /// Create children from a vector of nodes.
    pub fn from_nodes(nodes: Vec<Node>) -> Self {
        Children { nodes }
    }

    /// Add a child node.
    pub fn push(&mut self, node: Node) {
        self.nodes.push(node);
    }

    /// Render all children into a single fragment node.
    pub fn into_node(self) -> Node {
        if self.nodes.len() == 1 {
            if let Some(only) = self.nodes.into_iter().next() {
                return only;
            }
            Node::Empty
        } else if self.nodes.is_empty() {
            Node::Empty
        } else {
            Node::Fragment(self.nodes)
        }
    }

    /// Check if there are no children.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Get the number of children.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns a slice of child nodes.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
}

impl crate::node::IntoNode for Children {
    fn into_node(self) -> Node {
        self.into_node()
    }
}

impl From<Vec<Node>> for Children {
    fn from(nodes: Vec<Node>) -> Self {
        Children { nodes }
    }
}

impl From<Node> for Children {
    fn from(node: Node) -> Self {
        Children { nodes: vec![node] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Element;

    struct TestComponent;

    impl Component for TestComponent {
        fn render(&self) -> Node {
            Node::Element(Element::new("div").child(Node::text("test")))
        }
    }

    #[test]
    fn component_renders() {
        let comp = TestComponent;
        let node = comp.render();
        let html = crate::render::render_to_string(&node);
        assert_eq!(html, "<div>test</div>");
    }

    #[test]
    fn children_empty() {
        let children = Children::new();
        assert!(children.is_empty());
        assert_eq!(children.into_node(), Node::Empty);
    }

    #[test]
    fn children_single() {
        let children = Children::from_nodes(vec![Node::text("hello")]);
        assert_eq!(children.len(), 1);
        assert_eq!(children.into_node(), Node::Text("hello".to_string()));
    }

    #[test]
    fn children_multiple() {
        let children = Children::from_nodes(vec![Node::text("a"), Node::text("b")]);
        assert_eq!(children.len(), 2);
        let node = children.into_node();
        match node {
            Node::Fragment(nodes) => assert_eq!(nodes.len(), 2),
            _ => panic!("Expected fragment"),
        }
    }

    #[test]
    fn page_meta_default() {
        let meta = PageMeta::default();
        assert!(meta.title.is_none());
        assert!(meta.status.is_none());
    }

    #[test]
    fn page_meta_full_seo_and_json_ld() {
        let org = JsonLd::organization(
            "Yav Studio",
            "https://yav.rs",
            Some("https://yav.rs/logo.svg"),
        );
        let crumbs =
            JsonLd::breadcrumbs(&[("Home", "https://yav.rs/"), ("Docs", "https://yav.rs/docs")]);
        let meta = PageMeta::new()
            .title("Architecture")
            .title_template("%s | Yav")
            .description("Rust SSR framework")
            .keywords(["rust", "ssr", "yav"])
            .author("Isaac Yav")
            .canonical("https://yav.rs/about")
            .hreflang("fr", "https://yav.rs/fr/about")
            .robots(RobotsMeta::index_follow().max_snippet(160))
            .open_graph(
                "Architecture",
                "Rust SSR framework",
                "https://yav.rs/og.png",
            )
            .og_site_name("Yav.rs")
            .og_locale("en_US")
            .twitter_card("summary_large_image")
            .twitter_site("@yav_rs")
            .verification_google("g-token-123")
            .add_json_ld(&org)
            .add_json_ld(&crumbs);

        assert_eq!(
            meta.effective_title().as_deref(),
            Some("Architecture | Yav")
        );
        assert_eq!(
            apply_title_template("Architecture | Yav", Some("%s | Yav")),
            "Architecture | Yav"
        );

        let head = meta.render_head_tags();
        assert!(head.contains(r#"<meta name="description" content="Rust SSR framework" />"#));
        assert!(head.contains(r#"<meta name="keywords" content="rust, ssr, yav" />"#));
        assert!(head.contains(r#"<meta name="author" content="Isaac Yav" />"#));
        assert!(head.contains(r#"max-snippet:160"#));
        assert!(head.contains(r#"<link rel="canonical" href="https://yav.rs/about" />"#));
        assert!(head
            .contains(r#"<link rel="alternate" hreflang="fr" href="https://yav.rs/fr/about" />"#));
        assert!(head.contains(r#"<meta property="og:site_name" content="Yav.rs" />"#));
        assert!(head.contains(r#"<meta name="twitter:site" content="@yav_rs" />"#));
        assert!(head.contains(r#"<meta name="google-site-verification" content="g-token-123" />"#));
        assert_eq!(
            head.matches(r#"<script type="application/ld+json">"#)
                .count(),
            2
        );
    }
}
