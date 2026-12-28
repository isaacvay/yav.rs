# SEO & Metadata Engine

Yav includes a built-in search engine optimization (SEO) and social metadata engine.

---

## 1. Page Metadata & OpenGraph (`PageMeta`)

Configure rich metadata on your pages with builder methods:

```rust
use yav::prelude::*;

pub async fn blog_post() -> HtmlPage {
    let meta = PageMeta::new()
        .title("Comprendre le SSR avec Yav")
        .description("Guide complet sur l'architecture et les performances du framework Yav.")
        .canonical("https://exemple.com/blog/ssr-yav")
        .favicon("/favicon.ico")
        .open_graph(
            "Comprendre le SSR avec Yav",
            "Guide complet sur l'architecture et les performances du framework Yav.",
            "https://exemple.com/og-image.jpg"
        )
        .twitter_card("summary_large_image")
        .json_ld(r#"{
            "@context": "https://schema.org",
            "@type": "Article",
            "headline": "Comprendre le SSR avec Yav"
        }"#);

    let content = rsx! {
        <article class="max-w-2xl mx-auto py-8">
            <h1 class="text-3xl font-bold">Comprendre le SSR avec Yav</h1>
            <p class="mt-4">Article complet...</p>
        </article>
    };

    HtmlPage::from_meta(&meta, content)
}
```

This automatically generates complete HTML `<head>` tags:
- `<meta name="description" ...>`
- `<link rel="canonical" ...>`
- `<link rel="icon" ...>`
- `<meta property="og:title" ...>`
- `<meta property="og:description" ...>`
- `<meta property="og:image" ...>`
- `<meta property="og:type" content="website" />`
- `<meta name="twitter:card" content="summary_large_image" />`
- `<script type="application/ld+json">...</script>`

---

## 2. Dynamic Sitemap XML (`sitemap.xml`)

Generate standard XML sitemaps for Google, Bing, and other search engine crawlers:

```rust
use yav::prelude::*;
use yav_core::{Sitemap, SitemapEntry};

pub async fn sitemap_handler() -> Response {
    let sitemap = Sitemap::new()
        .add_entry(SitemapEntry {
            loc: "https://exemple.com/".into(),
            changefreq: Some("daily".into()),
            priority: Some(1.0),
            ..Default::default()
        })
        .add_entry(SitemapEntry {
            loc: "https://exemple.com/about".into(),
            changefreq: Some("monthly".into()),
            priority: Some(0.8),
            ..Default::default()
        })
        .add_url("https://exemple.com/components");

    sitemap_response(&sitemap)
}
```

Register manually in `YavApp` or simply create `src/routes/sitemap.rs` for automatic compile-time mounting at `/sitemap.xml` via `auto_routes!(app)`.

---

## 3. Dynamic `robots.txt`

```rust
use yav::prelude::*;
use yav_core::RobotsTxt;

pub async fn robots_handler() -> Response {
    let robots = RobotsTxt::new()
        .disallow("/admin")
        .disallow("/api/private")
        .sitemap("https://exemple.com/sitemap.xml");

    robots_response(&robots)
}
```

Register manually in `YavApp` or create `src/routes/robots.rs` for automatic compile-time mounting at `/robots.txt` via `auto_routes!(app)`.

---

## 4. Native Site-Wide SEO, Fluent `HtmlPage`, `SitemapIndex` & PNG Social Cards (`/_yav/og`)

### Global Site SEO Policy (`YavApp::seo` + `SiteSeo` + `JsonLd`)

Configure global SEO once on `YavApp::seo(...)` to automatically provide canonical URLs, title templates (`%s | Brand`), OpenGraph, Twitter Cards, robots policies, webmaster verification tags, and landing Schema.org JSON-LD across every SSR and SSG route:

```rust
use yav::prelude::*;

let seo = SiteSeo::new("https://acme.rs")
    .site_name("Acme Cloud")
    .title_template("%s | Acme Cloud")
    .default_description("Zero-VDOM Rust SSR & SSG web platform.")
    .default_og_image("/public/og-card.png")
    .twitter_site("@acme_rs")
    .with_home_json_ld(&JsonLd::organization("Acme Cloud", "https://acme.rs", Some("https://acme.rs/public/favicon.svg")));

let app = YavApp::new()
    .seo(seo)
    .get("/private", || async {
        HtmlPage::new(rsx! { <h1>"Admin"</h1> })
            .title("Admin")
            .noindex()
    });
```

### Fluent SEO Builders & Crawler-Ready PNG Social Cards (`/_yav/og`)

`HtmlPage` exposes fluent SEO helpers alongside `PageMeta` (`RobotsMeta`, `ArticleMeta`, `JsonLd::breadcrumbs`, `JsonLd::article`, `JsonLd::faq`, `hreflang`):
- `HtmlPage::new(node).title("Pricing").description("...").canonical("...").open_graph(...).twitter_card("summary_large_image", Some("@acme")).json_ld_schema(&JsonLd::webpage(...)).noindex()`
- `/_yav/og?title=...&format=png` (`og_image_png_url`) renders a pure-Rust 1200x630 PNG social card compatible with WhatsApp, X/Twitter, Discord, LinkedIn, and Facebook crawlers in addition to crisp SVG cards (`format=svg`).
- `Sitemap` supports `<xhtml:link rel="alternate" hreflang="..." />` (`.alternate(...)`), `<image:image>` (`.image(...)`), and `SitemapIndex` for 50,000+ URLs.
- `RobotsTxt` supports `.crawl_delay(secs)` and `.host(...)`.

---

## 5. Real-Time Core Web Vitals Telemetry (`/_yav/vitals`)

Track Google Core Web Vitals (**LCP**, **CLS**, **INP**, **FID**, **FCP**, **TTFB**) without third-party tracking scripts:

1. Inject the zero-dependency client beacon script into your document shell:
```rust
use yav::prelude::*;

let html = document_shell(
    "My Application",
    "",
    render_to_string(&page),
    yav_vitals_script(), // Injects lightweight PerformanceObserver beacon
);
```

2. Telemetry beacons are automatically ingested at `POST /_yav/vitals` via `navigator.sendBeacon`.
3. In-memory [`VitalsCollector`] computes live P75 percentiles, averages, and good/poor rating distributions:
```rust
use yav::prelude::*;

let snapshot: VitalsSummary = global_vitals().summary();
println!("P75 LCP: {} ms ({}% good)", 
    snapshot.metrics.get("LCP").map(|m| m.p75).unwrap_or(0.0),
    snapshot.metrics.get("LCP").map(|m| m.good_percent).unwrap_or(0.0)
);
```

A live JSON summary is accessible at `GET /_yav/vitals`.

---

## 6. Web Font Optimization & Zero-CLS Fallback Metrics (`next/font` Parity)

Prevent Cumulative Layout Shift (CLS = 0) and eliminate Flash of Unstyled Text (FOUT):

### Google Fonts with zero-CLS overrides (requires relaxed CSP):
> **CSP Note:** `GoogleFont` emits `<link>` tags to `fonts.googleapis.com` and `fonts.gstatic.com`, which are blocked by Yav's default strict zero-CDN CSP (`style-src 'self' 'unsafe-inline'; font-src 'self' data:`). Prefer `LocalFont` with self-hosted `.woff2` files under `/public/fonts/` unless your app explicitly allows those origins in its CSP policy.
```rust
use yav::prelude::*;

let font = GoogleFont::new("Inter")
    .weights(&[400, 600, 700])
    .display(FontDisplay::Swap);

let view = rsx! {
    <Head>
        { font }
    </Head>
    <main class="font-inter">
        <h1>"Zero-CLS Stabilized Typography"</h1>
    </main>
};
```

This automatically generates:
- `<link rel="preconnect" href="https://fonts.googleapis.com">`
- `<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>`
- `<link rel="stylesheet" href="...">`
- Size-adjusting `@font-face` fallback overrides matching x-height and ascent/descent of system fonts (`Arial`/`Helvetica`) with zero layout shift.

### Local Font Files:
```rust
use yav::prelude::*;

let local_font = LocalFont::new("GeistSans", "/fonts/geist-regular.woff2")
    .weight("400 800")
    .preload(true);
```

---

## 7. Internationalization (i18n)

Yav provides a zero-dependency translation and locale resolution engine:

```rust
use yav::prelude::*;

// 1. Configure translations catalog
let i18n = I18n::new("en")
    .supported_locales(["en", "fr", "es"])
    .add_translation("en", "welcome", "Welcome, {name}!")
    .add_translation("fr", "welcome", "Bienvenue, {name} !");

// 2. Resolve preferred locale from user headers or cookies
let locale = i18n.resolve_locale(Some("fr-FR,fr;q=0.9,en;q=0.8"), None);
assert_eq!(locale, "fr");

// 3. Translate with parameter interpolation
let greeting = i18n.translate(&locale, "welcome", &[("name", "Alice")]);
assert_eq!(greeting, "Bienvenue, Alice !");
```

---

## 8. Flash Messages & Server Actions

Cookie-backed one-time notifications that persist across redirects:

```rust
use yav::prelude::*;

pub async fn handle_checkout(flash: Flash) -> ActionResult {
    // Process order...
    flash.success("Your order #1234 has been confirmed!");
    ActionResponse::redirect("/orders")
}

pub async fn orders_page(flash: Flash) -> HtmlPage {
    rsx! {
        <ToastContainer position="bottom-right">
            {flash.incoming().iter().map(|msg| {
                rsx! {
                    <Toast 
                        level={match msg.level {
                            FlashLevel::Success => ToastLevel::Success,
                            FlashLevel::Error => ToastLevel::Error,
                            FlashLevel::Warning => ToastLevel::Warning,
                            FlashLevel::Info => ToastLevel::Info,
                        }} 
                        message={msg.message.clone()} 
                    />
                }
            })}
        </ToastContainer>
    }
}
```

---

## 9. Production Health Checks & Observability

Kubernetes-ready probes and in-memory SSR telemetry:

```rust
use yav::prelude::*;

let app = YavApp::new()
    .get("/healthz", healthz)
    .get("/readyz", readyz);
```

* `/healthz`: returns HTTP 200 with `"status": "ok"` and `"version"` set to the crate version (`CARGO_PKG_VERSION`, currently `0.3.1`).
* `/readyz`: returns HTTP 200 `"ready"`.
* `ServerMetrics`: tracks total requests, errors, and average SSR rendering latencies in milliseconds.

## 10. Typed Content Collections & RSS 2.0 (`yav_server::content`)

Load Markdown/frontmatter collections (`load_collection`, `parse_content_entry`), filter/paginate entries (`filter_entries`, `paginate_entries`), generate heading tables of contents (`extract_toc`), reading-time estimates (`estimate_reading_time_mins`), and XML-escaped RSS 2.0 feeds (`generate_rss_feed`). With feature `markdown`, body rendering uses `pulldown-cmark` GFM.

## 11. Disk-Cached Image Optimization & OG Rasterization

- Enable persistent disk caching for `/_yav/image` via `YavApp::image_disk_cache(dir)` (atomic writes, symlink refusal, oldest-first pruning via `yav_build::cache_store`).
- Opt into `svg-raster` (`resvg 0.51`) and `ttf-fonts` (`ab_glyph 0.2`) for full SVG-to-PNG rasterization and TrueType text rendering inside `/_yav/og`.
