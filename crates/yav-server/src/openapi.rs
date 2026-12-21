//! OpenAPI 3.1 schema generator and embedded API documentation pages.
//!
//! Generates compliant OpenAPI JSON descriptions for hybrid full-stack
//! applications and serves **offline, dependency-free** reference pages. The
//! pages are static HTML (no CDN bundles, no JavaScript); mount a real Scalar
//! or Swagger UI application yourself if you need an interactive explorer.

use std::collections::HashMap;

use axum::{
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

/// An API endpoint documentation record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEndpoint {
    pub path: String,
    pub method: String,
    pub summary: String,
    pub tags: Vec<String>,
}

/// OpenAPI 3.1 Specification builder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenApiSpec {
    pub title: String,
    pub version: String,
    pub description: String,
    pub endpoints: Vec<ApiEndpoint>,
    #[serde(default)]
    pub schemas: HashMap<String, serde_json::Value>,
}

impl OpenApiSpec {
    /// Create a new OpenAPI specification for an application.
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            description: String::new(),
            endpoints: Vec::new(),
            schemas: HashMap::new(),
        }
    }

    /// Populate an OpenAPI specification automatically from registered `(method, path)` pairs.
    #[must_use]
    pub fn from_routes<'a>(
        title: impl Into<String>,
        version: impl Into<String>,
        routes: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        let mut spec = Self::new(title, version);
        for (method, path) in routes {
            let tag = path
                .trim_start_matches('/')
                .split('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            spec = spec.endpoint(
                path,
                method,
                format!("{} {path}", method.to_uppercase()),
                tag,
            );
        }
        spec
    }

    /// Set API description.
    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.description = desc.into();
        self
    }

    /// Register a JSON Schema object under `components.schemas[name]` (e.g. from `#[derive(ApiSchema)]`).
    pub fn schema_raw(mut self, name: impl Into<String>, raw_json_schema: &str) -> Self {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json_schema) {
            self.schemas.insert(name.into(), val);
        }
        self
    }

    /// Register an API endpoint.
    pub fn endpoint(
        mut self,
        path: impl Into<String>,
        method: impl Into<String>,
        summary: impl Into<String>,
        tag: impl Into<String>,
    ) -> Self {
        self.endpoints.push(ApiEndpoint {
            path: path.into(),
            method: method.into().to_uppercase(),
            summary: summary.into(),
            tags: vec![tag.into()],
        });
        self
    }

    /// Render standard OpenAPI 3.1 JSON format.
    pub fn to_json(&self) -> String {
        let mut paths_map: HashMap<String, serde_json::Value> = HashMap::new();

        for ep in &self.endpoints {
            let method_key = ep.method.to_lowercase();
            let op = serde_json::json!({
                "summary": ep.summary,
                "tags": ep.tags,
                "responses": {
                    "200": {
                        "description": "Succès"
                    }
                }
            });

            paths_map
                .entry(ep.path.clone())
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .map(|obj| obj.insert(method_key, op));
        }

        let doc = if self.schemas.is_empty() {
            serde_json::json!({
                "openapi": "3.1.0",
                "info": {
                    "title": self.title,
                    "version": self.version,
                    "description": self.description,
                },
                "paths": paths_map
            })
        } else {
            serde_json::json!({
                "openapi": "3.1.0",
                "info": {
                    "title": self.title,
                    "version": self.version,
                    "description": self.description,
                },
                "paths": paths_map,
                "components": {
                    "schemas": self.schemas
                }
            })
        };

        serde_json::to_string_pretty(&doc).unwrap_or_default()
    }

    /// Convert into an Axum [`Response`] with `Content-Type: application/json`.
    pub fn into_response(&self) -> Response {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            self.to_json(),
        )
            .into_response()
    }
}

/// Build a dependency-free, offline API reference page.
///
/// The previous implementation claimed to be "self-contained" while loading
/// Scalar from `cdn.jsdelivr.net` and Swagger UI from `unpkg.com`. Those CDN
/// bundles require network access and are blocked by a strict CSP. This page
/// loads no external script, stylesheet or font and uses no JavaScript at all.
fn offline_reference_html(title: &str, spec_url: &str, flavor: &str) -> String {
    let escaped_title = yav_core::escape_html(title);
    let escaped_flavor = yav_core::escape_html(flavor);
    let escaped_url = yav_core::escape_attribute(spec_url);
    let url_text = yav_core::escape_html(spec_url);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{escaped_title}</title>
<style>
:root {{ color-scheme: light dark; }}
body {{ font: 16px/1.6 system-ui, sans-serif; margin: 0; padding: 2rem; }}
main {{ max-width: 48rem; margin: 0 auto; }}
code {{ background: rgba(127,127,127,.15); padding: .1rem .3rem; border-radius: .25rem; }}
</style>
</head>
<body>
<main>
<h1>{escaped_title}</h1>
<p>Offline API reference ({escaped_flavor}). This page is genuinely self-contained: no external scripts, stylesheets or fonts, and no JavaScript, so it works offline and behind a strict Content-Security-Policy.</p>
<p>OpenAPI 3.1 document: <a href="{escaped_url}"><code>{url_text}</code></a></p>
<p>For an interactive explorer, mount a viewer of your choice yourself; the framework deliberately does not fetch third-party CDN bundles.</p>
</main>
</body>
</html>"#
    )
}

fn render_offline_reference(title: &str, spec_url: &str, flavor: &str) -> Response {
    let html = offline_reference_html(title, spec_url, flavor);
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(html),
    )
        .into_response()
}

/// Render the offline Scalar-flavoured API reference page.
///
/// This is a static HTML page, not the upstream Scalar JS application.
pub fn scalar_ui_handler(title: &str, spec_url: &str) -> Response {
    render_offline_reference(title, spec_url, "Scalar layout")
}

/// Render the offline Swagger-flavoured API reference page.
///
/// This is a static HTML page, not the upstream Swagger UI JS application.
pub fn swagger_ui_handler(title: &str, spec_url: &str) -> Response {
    render_offline_reference(title, spec_url, "Swagger layout")
}

/// Build a zero-CDN interactive OpenAPI 3.1 explorer page (filterable endpoints,
/// method badges, schema viewer, and same-origin "Try it" requests).
///
/// All dynamic values from the fetched OpenAPI JSON are inserted via `textContent`
/// (never `innerHTML`), and the optional CSP `nonce` is attached to the inline script.
#[must_use]
pub fn openapi_explorer_html(title: &str, spec_url: &str, nonce: Option<&str>) -> String {
    let escaped_title = yav_core::escape_html(title);
    let escaped_spec = serde_json::to_string(spec_url)
        .unwrap_or_else(|_| "\"/openapi.json\"".to_string())
        .replace('<', r"\u003c");
    let nonce_attr = nonce
        .map(|n| format!(" nonce=\"{}\"", yav_core::escape_attribute(n)))
        .unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{escaped_title}</title>
<style>
:root {{ color-scheme: light dark; font-family: system-ui, sans-serif; }}
body {{ margin: 0; padding: 1.5rem; }}
main {{ max-width: 60rem; margin: 0 auto; }}
input[type=search] {{ width: 100%; padding: .6rem .8rem; margin: 1rem 0; border: 1px solid rgba(127,127,127,.4); border-radius: .4rem; font-size: .95rem; }}
.op {{ border: 1px solid rgba(127,127,127,.3); border-radius: .5rem; margin-bottom: .75rem; padding: .75rem 1rem; }}
.row {{ display: flex; gap: .6rem; align-items: center; flex-wrap: wrap; }}
.badge {{ font-weight: 700; font-size: .75rem; padding: .2rem .5rem; border-radius: .25rem; text-transform: uppercase; background: #1e293b; color: #f8fafc; }}
.GET {{ background: #0f766e; }} .POST {{ background: #1d4ed8; }} .PUT,.PATCH {{ background: #b45309; }} .DELETE {{ background: #b91c1c; }}
button {{ margin-left: auto; padding: .35rem .7rem; border-radius: .3rem; border: 1px solid rgba(127,127,127,.4); cursor: pointer; background: transparent; color: inherit; }}
pre {{ margin-top: .6rem; padding: .75rem; border-radius: .4rem; background: rgba(127,127,127,.12); overflow-x: auto; font-size: .85rem; }}
</style>
</head>
<body>
<main>
<h1>{escaped_title}</h1>
<input id="filter" type="search" placeholder="Filter endpoints by path, method, or summary..." />
<div id="list">Loading OpenAPI document...</div>
</main>
<script{nonce_attr}>
(async function() {{
  var specUrl = {escaped_spec};
  var list = document.getElementById('list');
  var filter = document.getElementById('filter');
  var ops = [];
  function render(q) {{
    list.textContent = '';
    var needle = (q || '').toLowerCase();
    ops.filter(function(o) {{
      return !needle || (o.method + ' ' + o.path + ' ' + o.summary).toLowerCase().indexOf(needle) !== -1;
    }}).forEach(function(o) {{
      var card = document.createElement('div');
      card.className = 'op';
      var row = document.createElement('div');
      row.className = 'row';
      var badge = document.createElement('span');
      badge.className = 'badge ' + o.method;
      badge.textContent = o.method;
      var code = document.createElement('code');
      code.textContent = o.path;
      var summary = document.createElement('span');
      summary.textContent = o.summary;
      row.appendChild(badge);
      row.appendChild(code);
      row.appendChild(summary);
      var out = document.createElement('pre');
      out.hidden = true;
      var btn = document.createElement('button');
      btn.type = 'button';
      btn.textContent = 'Try it';
      btn.addEventListener('click', async function() {{
        out.hidden = false;
        out.textContent = 'Requesting...';
        try {{
          var r = await fetch(o.path, {{ method: o.method }});
          var txt = await r.text();
          out.textContent = 'HTTP ' + r.status + '\n' + txt.slice(0, 4096);
        }} catch (err) {{
          out.textContent = 'Request error: ' + String(err);
        }}
      }});
      row.appendChild(btn);
      card.appendChild(row);
      card.appendChild(out);
      list.appendChild(card);
    }});
    if (!list.childNodes.length) list.textContent = 'No matching endpoints.';
  }}
  try {{
    var res = await fetch(specUrl);
    var doc = await res.json();
    var paths = doc.paths || {{}};
    Object.keys(paths).sort().forEach(function(p) {{
      Object.keys(paths[p]).forEach(function(m) {{
        var meta = paths[p][m] || {{}};
        ops.push({{ path: p, method: m.toUpperCase(), summary: meta.summary || '' }});
      }});
    }});
    render('');
    filter.addEventListener('input', function(e) {{ render(e.target.value); }});
  }} catch (err) {{
    list.textContent = 'Failed to load OpenAPI spec: ' + String(err);
  }}
}})();
</script>
</body>
</html>"#
    )
}

/// Serve the zero-CDN interactive OpenAPI explorer page with optional CSP nonce.
pub fn openapi_explorer_handler(title: &str, spec_url: &str, nonce: Option<&str>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(openapi_explorer_html(title, spec_url, nonce)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_openapi_spec_generation() {
        let spec = OpenApiSpec::new("Yav API", "1.0.0")
            .description("Service API pour application Yav")
            .endpoint("/api/v1/users", "get", "Liste des utilisateurs", "Users")
            .endpoint("/api/v1/users", "post", "Créer un utilisateur", "Users");

        let json = spec.to_json();
        assert!(json.contains("openapi"));
        assert!(json.contains("3.1.0"));
        assert!(json.contains("Yav API"));
        assert!(json.contains("/api/v1/users"));
        assert!(json.contains("Liste des utilisateurs"));
    }

    #[test]
    fn test_reference_pages_are_truly_self_contained() {
        let scalar = offline_reference_html("My API", "/openapi.json", "Scalar layout");
        let swagger = offline_reference_html("My API", "/openapi.json", "Swagger layout");
        for html in [&scalar, &swagger] {
            assert!(html.contains("<title>My API</title>"));
            assert!(html.contains(r#"href="/openapi.json""#));
            assert!(!html.contains("<script"));
            assert!(!html.contains("cdn.jsdelivr.net"));
            assert!(!html.contains("unpkg.com"));
            assert!(!html.contains("https://"));
            assert!(!html.contains("http://"));
        }
    }

    #[test]
    fn test_reference_page_escapes_title_and_spec_url() {
        let html = offline_reference_html(
            "<script>alert(1)</script>",
            "\"/onmouseover=alert(1)",
            "Scalar layout",
        );
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(!html.contains(r#""/onmouseover"#));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&quot;"));
    }

    #[test]
    fn test_from_routes_and_interactive_explorer_html() {
        let spec =
            OpenApiSpec::from_routes("Demo", "1.0.0", [("get", "/users"), ("post", "/users")]);
        let json = spec.to_json();
        assert!(json.contains("/users"));
        let html = openapi_explorer_html("Demo Explorer", "/openapi.json", Some("abc123"));
        assert!(html.contains("nonce=\"abc123\""));
        assert!(html.contains("textContent"));
        assert!(!html.contains("innerHTML"));
        assert!(!html.contains("cdn.jsdelivr.net"));
    }
}
