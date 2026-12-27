//! Integrated LiveDashboard & Read-Only DB Studio (`/_yav/studio`).
//!
//! Rivaling Phoenix LiveDashboard / Laravel Pulse / Prisma Studio with **zero CDN
//! assets** and strict CSP-nonce compatibility:
//! - Process health, uptime, latency histogram (`p50`/`p95`/`p99` when supplied).
//! - Registered routes table and active feature flags overview.
//! - Background job queue & DLQ snapshot.
//! - Safe read-only SQL table browser backed by [`AsyncDatabaseAdapter`].

use std::sync::Arc;

use axum::extract::Query;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};
use yav_core::escape_html;

use crate::async_adapters::{AsyncDatabaseAdapter, SqlRow};
use crate::middleware::CspNonce;

/// Recorded slow SQL query entry surfaced inside Yav Studio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowQueryEntry {
    pub sql: String,
    pub duration_ms: f64,
    pub recorded_at_epoch: u64,
}

/// Bounded ring buffer tracking recent slow SQL queries.
#[derive(Clone, Debug)]
pub struct SlowQueryLog {
    entries: Arc<std::sync::Mutex<std::collections::VecDeque<SlowQueryEntry>>>,
    max_entries: usize,
    threshold_ms: f64,
}

impl Default for SlowQueryLog {
    fn default() -> Self {
        Self::new(100, 100.0)
    }
}

impl SlowQueryLog {
    #[must_use]
    pub fn new(max_entries: usize, threshold_ms: f64) -> Self {
        Self {
            entries: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            max_entries: max_entries.max(8),
            threshold_ms: threshold_ms.max(1.0),
        }
    }

    pub fn record_if_slow(&self, sql: impl Into<String>, duration_ms: f64) {
        if duration_ms < self.threshold_ms {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= self.max_entries {
            guard.pop_front();
        }
        guard.push_back(SlowQueryEntry {
            sql: sql.into(),
            duration_ms,
            recorded_at_epoch: now,
        });
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<SlowQueryEntry> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }
}

/// Snapshot of runtime telemetry rendered by [`render_studio_html`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioSnapshot {
    pub app_name: String,
    pub version: String,
    pub uptime_secs: u64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub total_requests: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub jobs_pending: usize,
    pub jobs_running: usize,
    pub jobs_dlq: usize,
    pub routes: Vec<(String, String)>,
    pub flags: Vec<(String, bool)>,
    pub tables: Vec<String>,
    pub selected_table: Option<String>,
    pub preview_rows: Vec<SqlRow>,
    pub slow_queries: Vec<SlowQueryEntry>,
}

/// Validate a SQL table identifier to prevent SQL injection in Studio browsing.
///
/// Only ASCII letters, digits, underscores, and an optional `schema.` prefix are permitted.
#[must_use]
pub fn is_safe_table_identifier(name: &str) -> bool {
    if name.is_empty() || name.len() > 128 {
        return false;
    }
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() > 2 {
        return false;
    }
    parts.iter().all(|p| {
        !p.is_empty()
            && p.bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// Query parameters for `/_yav/studio`.
#[derive(Debug, Deserialize, Default)]
pub struct StudioQuery {
    pub table: Option<String>,
    pub limit: Option<u32>,
}

/// Render a self-contained, zero-CDN, CSP-nonce-safe HTML dashboard for [`StudioSnapshot`].
#[must_use]
pub fn render_studio_html(snapshot: &StudioSnapshot, nonce: &str) -> String {
    let safe_nonce = yav_core::escape_attribute(nonce);
    let cache_total = snapshot.cache_hits + snapshot.cache_misses;
    let hit_rate = if cache_total > 0 {
        (snapshot.cache_hits as f64 / cache_total as f64) * 100.0
    } else {
        0.0
    };

    let mut tables_html = String::new();
    for t in &snapshot.tables {
        let et = escape_html(t);
        let active = snapshot.selected_table.as_deref() == Some(t.as_str());
        let cls = if active { "pill active" } else { "pill" };
        tables_html.push_str(&format!(
            "<a class=\"{cls}\" href=\"?table={et}\">{et}</a> "
        ));
    }

    let mut rows_html = String::new();
    if let Some(first) = snapshot.preview_rows.first() {
        rows_html.push_str("<table><thead><tr>");
        for col in first.column_names() {
            rows_html.push_str(&format!("<th>{}</th>", escape_html(col)));
        }
        rows_html.push_str("</tr></thead><tbody>");
        for row in &snapshot.preview_rows {
            rows_html.push_str("<tr>");
            for col in row.column_names() {
                let txt = row
                    .get(col)
                    .map(|v| v.display_string())
                    .unwrap_or_else(|| "NULL".to_string());
                rows_html.push_str(&format!("<td>{}</td>", escape_html(&txt)));
            }
            rows_html.push_str("</tr>");
        }
        rows_html.push_str("</tbody></table>");
    } else if snapshot.selected_table.is_some() {
        rows_html.push_str("<p class=\"muted\">No rows returned.</p>");
    }

    let mut routes_html = String::new();
    for (method, path) in &snapshot.routes {
        routes_html.push_str(&format!(
            "<tr><td><code>{}</code></td><td><code>{}</code></td></tr>",
            escape_html(method),
            escape_html(path)
        ));
    }

    let mut flags_html = String::new();
    for (flag, enabled) in &snapshot.flags {
        let badge = if *enabled { "ON" } else { "OFF" };
        flags_html.push_str(&format!(
            "<tr><td><code>{}</code></td><td><span class=\"badge {}\">{badge}</span></td></tr>",
            escape_html(flag),
            if *enabled { "ok" } else { "off" }
        ));
    }

    let mut slow_html = String::new();
    for q in &snapshot.slow_queries {
        slow_html.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{:.1}ms</td></tr>",
            escape_html(&q.sql),
            q.duration_ms
        ));
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{app} — Yav Studio</title>
<style nonce="{safe_nonce}">
body{{font-family:system-ui,-apple-system,sans-serif;background:#0b1120;color:#e2e8f0;margin:0;padding:24px}}
h1,h2{{margin:0 0 12px}}.grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(170px,1fr));gap:12px;margin-bottom:24px}}
.card{{background:#111827;border:1px solid #1f2937;border-radius:10px;padding:16px}}.val{{font-size:1.6rem;font-weight:700;color:#38bdf8}}
.muted{{color:#94a3b8;font-size:.85rem}}table{{width:100%;border-collapse:collapse;font-size:.85rem}}
th,td{{text-align:left;padding:8px 10px;border-bottom:1px solid #1f2937}}th{{color:#94a3b8}}
.pill{{display:inline-block;padding:4px 10px;border-radius:999px;background:#1e293b;color:#e2e8f0;text-decoration:none;margin:2px;font-size:.85rem}}
.pill.active{{background:#0284c7}}.badge{{padding:2px 8px;border-radius:999px;font-size:.75rem}}.ok{{background:#065f46}}.off{{background:#374151}}
section{{background:#111827;border:1px solid #1f2937;border-radius:10px;padding:16px;margin-bottom:18px;overflow-x:auto}}
</style>
</head>
<body>
<h1>{app} <span class="muted">v{ver} · Yav Studio &amp; LiveDashboard</span></h1>
<div class="grid">
  <div class="card"><div class="muted">Uptime</div><div class="val" id="st-up">{up}s</div></div>
  <div class="card"><div class="muted">Latency p50 / p95 / p99</div><div class="val" id="st-lat">{p50:.1} / {p95:.1} / {p99:.1}ms</div></div>
  <div class="card"><div class="muted">Requests</div><div class="val" id="st-req">{reqs}</div></div>
  <div class="card"><div class="muted">Cache Hit Rate</div><div class="val">{hr:.1}%</div></div>
  <div class="card"><div class="muted">Jobs (P / R / DLQ)</div><div class="val" id="st-jobs">{jp} / {jr} / {jd}</div></div>
</div>
<section>
  <h2>Database Studio (read-only)</h2>
  <div style="margin-bottom:10px">{tables}</div>
  {rows}
</section>
<section>
  <h2>Slow Queries ({sqc})</h2>
  <table><thead><tr><th>SQL</th><th>Duration</th></tr></thead><tbody>{slow}</tbody></table>
</section>
<section>
  <h2>Routes ({rc})</h2>
  <table><thead><tr><th>Method</th><th>Path</th></tr></thead><tbody>{routes}</tbody></table>
</section>
<section>
  <h2>Feature Flags ({fc})</h2>
  <table><thead><tr><th>Flag</th><th>State</th></tr></thead><tbody>{flags}</tbody></table>
</section>
<script nonce="{safe_nonce}">(function(){{if(!window.EventSource)return;var es=new EventSource('events');es.onmessage=function(e){{try{{var s=JSON.parse(e.data);var u=document.getElementById('st-up');if(u)u.textContent=s.uptime_secs+'s';var r=document.getElementById('st-req');if(r)r.textContent=String(s.total_requests);var l=document.getElementById('st-lat');if(l)l.textContent=s.p50_ms.toFixed(1)+' / '+s.p95_ms.toFixed(1)+' / '+s.p99_ms.toFixed(1)+'ms';var j=document.getElementById('st-jobs');if(j)j.textContent=s.jobs_pending+' / '+s.jobs_running+' / '+s.jobs_dlq;}}catch(_){{}}}};}})();</script>
</body>
</html>"#,
        app = escape_html(&snapshot.app_name),
        ver = escape_html(&snapshot.version),
        up = snapshot.uptime_secs,
        p50 = snapshot.p50_ms,
        p95 = snapshot.p95_ms,
        p99 = snapshot.p99_ms,
        reqs = snapshot.total_requests,
        hr = hit_rate,
        jp = snapshot.jobs_pending,
        jr = snapshot.jobs_running,
        jd = snapshot.jobs_dlq,
        tables = tables_html,
        rows = rows_html,
        sqc = snapshot.slow_queries.len(),
        slow = slow_html,
        rc = snapshot.routes.len(),
        routes = routes_html,
        fc = snapshot.flags.len(),
        flags = flags_html,
    )
}

/// Build an Axum router serving Yav Studio (`GET /` HTML, `GET /snapshot` JSON, `GET /events` live SSE).
///
/// **Security**: Always mount behind admin authentication middleware in production.
pub fn studio_router(
    app_name: impl Into<String>,
    version: impl Into<String>,
    db: Option<Arc<dyn AsyncDatabaseAdapter>>,
    routes: Vec<(String, String)>,
) -> Router {
    studio_router_with_slow_queries(app_name, version, db, routes, SlowQueryLog::default())
}

/// Variant of [`studio_router`] attaching a [`SlowQueryLog`] ring buffer for live inspection.
pub fn studio_router_with_slow_queries(
    app_name: impl Into<String>,
    version: impl Into<String>,
    db: Option<Arc<dyn AsyncDatabaseAdapter>>,
    routes: Vec<(String, String)>,
    slow_queries: SlowQueryLog,
) -> Router {
    let app_name = app_name.into();
    let version = version.into();
    let started_at = std::time::Instant::now();

    let build_snapshot = {
        let app_name = app_name.clone();
        let version = version.clone();
        let db = db.clone();
        let slow_queries = slow_queries.clone();
        move |query: StudioQuery| {
            let app_name = app_name.clone();
            let version = version.clone();
            let db = db.clone();
            let routes = routes.clone();
            let slow_queries = slow_queries.clone();
            async move {
                let mut snap = StudioSnapshot {
                    app_name,
                    version,
                    uptime_secs: started_at.elapsed().as_secs(),
                    routes,
                    slow_queries: slow_queries.snapshot(),
                    ..Default::default()
                };
                if let Some(ref adapter) = db {
                    if let Ok(tables) = adapter.list_tables().await {
                        snap.tables = tables;
                    }
                    if let Some(tbl) = query.table {
                        if is_safe_table_identifier(&tbl) && snap.tables.iter().any(|t| t == &tbl) {
                            let lim = query.limit.unwrap_or(50).clamp(1, 200);
                            let sql = format!("SELECT * FROM {tbl} LIMIT {lim}");
                            if let Ok(rows) = adapter.query(&sql, &[]).await {
                                snap.selected_table = Some(tbl);
                                snap.preview_rows = rows;
                            }
                        }
                    }
                }
                snap
            }
        }
    };

    let html_fn = build_snapshot.clone();
    let sse_fn = build_snapshot.clone();
    Router::new()
        .route(
            "/",
            get(move |Query(q): Query<StudioQuery>| {
                let html_fn = html_fn.clone();
                async move {
                    let snap = html_fn(q).await;
                    let nonce = yav_core::use_context::<CspNonce>()
                        .map(|n| n.0)
                        .unwrap_or_else(|| CspNonce::generate().0);
                    let html = render_studio_html(&snap, &nonce);
                    let mut resp = (StatusCode::OK, html).into_response();
                    resp.headers_mut().insert(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("text/html; charset=utf-8"),
                    );
                    resp
                }
            }),
        )
        .route(
            "/snapshot",
            get(move |Query(q): Query<StudioQuery>| {
                let build_snapshot = build_snapshot.clone();
                async move { axum::Json(build_snapshot(q).await) }
            }),
        )
        .route(
            "/events",
            get(move || {
                let sse_fn = sse_fn.clone();
                async move {
                    let (tx, stream) = crate::sse::sse_channel(8);
                    tokio::spawn(async move {
                        let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
                        loop {
                            tokio::select! {
                                _ = tx.closed() => break,
                                _ = tick.tick() => {
                                    let snap = sse_fn(StudioQuery::default()).await;
                                    let json = serde_json::to_string(&snap).unwrap_or_default();
                                    if tx.send(crate::sse::SseMsg::new(json)).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                    });
                    crate::sse::sse_response(stream)
                }
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_table_identifier() {
        assert!(is_safe_table_identifier("users"));
        assert!(is_safe_table_identifier("public.audit_logs_2"));
        assert!(!is_safe_table_identifier("users; DROP TABLE x"));
        assert!(!is_safe_table_identifier("1abc"));
        assert!(!is_safe_table_identifier("a.b.c"));
        assert!(!is_safe_table_identifier(""));
    }

    #[test]
    fn test_render_studio_html_escapes_and_uses_nonce() {
        let snap = StudioSnapshot {
            app_name: "<script>alert(1)</script>".into(),
            version: "0.3.0".into(),
            uptime_secs: 120,
            p50_ms: 2.3,
            p95_ms: 8.7,
            p99_ms: 15.2,
            total_requests: 5000,
            cache_hits: 90,
            cache_misses: 10,
            jobs_pending: 2,
            jobs_running: 1,
            jobs_dlq: 0,
            routes: vec![("GET".into(), "/".into())],
            flags: vec![("new_ui".into(), true)],
            tables: vec!["users".into()],
            ..Default::default()
        };
        let html = render_studio_html(&snap, "n0nc3");
        assert!(html.contains("nonce=\"n0nc3\""));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("90.0%"));
        assert!(html.contains("users"));
    }
}
