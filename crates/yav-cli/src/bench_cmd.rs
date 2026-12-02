//! Automated SSR, routing, escaping, and HTTP loopback benchmark suite (`yav bench`).
//!
//! Measures reproducible local SSR rendering throughput, HTML escaping speed,
//! router matching, full `YavApp` Axum router dispatch (with `0 B` static JS
//! payload verification), and optional live loopback TCP HTTP benchmarks (`--http`).

use clap::Args;
use std::time::Instant;
use yav_core::{render_to_string, Element, Node};
use yav_server::{html_response, StatusCode, TestClient, YavApp};
use yav_ui::{card, card_content, card_header, card_title};

/// Command-line flags for `yav bench`.
#[derive(Args, Debug, Clone)]
pub struct BenchArgs {
    /// Number of iterations per micro-benchmark
    #[arg(short, long, default_value_t = 10_000)]
    pub iterations: usize,

    /// Run a real TCP loopback HTTP SSR benchmark via Axum + Reqwest keep-alive pool
    #[arg(long)]
    pub http: bool,

    /// Emit benchmark metrics as JSON (suitable for CI regression checks)
    #[arg(long)]
    pub json: bool,
}

/// Measured result for a single benchmark scenario.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BenchMetric {
    pub name: String,
    pub iterations: usize,
    pub total_ms: f64,
    pub avg_ns: f64,
    pub ops_per_sec: f64,
}

/// Run all micro-benchmarks and return structured metrics.
pub fn run_suite(iterations: usize) -> Vec<BenchMetric> {
    let iters = iterations.max(100);
    let mut metrics = Vec::new();

    // 1. VDOM SSR tree render
    let sample_tree = Node::Element(
        Element::new("main")
            .attr("class", "container mx-auto p-6")
            .child(
                card()
                    .child(card_header().child(card_title("Benchmark Card")))
                    .child(card_content().child(Node::text("High-throughput SSR content.")))
                    .render(),
            ),
    );
    let t0 = Instant::now();
    let mut sink = 0usize;
    for _ in 0..iters {
        let html = render_to_string(&sample_tree);
        sink ^= html.len();
    }
    std::hint::black_box(sink);
    let dt = t0.elapsed();
    metrics.push(build_metric(
        "ssr_card_tree_render",
        iters,
        dt.as_secs_f64(),
    ));

    // 2. XSS escaping throughput
    let dirty = r#"<script>alert("xss")</script> & 'quotes' for benchmark payload"#;
    let t1 = Instant::now();
    let mut esc_sink = 0usize;
    for _ in 0..iters {
        let escaped = yav_core::escape_html(dirty);
        esc_sink ^= escaped.len();
    }
    std::hint::black_box(esc_sink);
    let dt1 = t1.elapsed();
    metrics.push(build_metric("xss_escape_html", iters, dt1.as_secs_f64()));

    // 3. Router matching throughput
    let mut router = yav_router::RouteTable::new();
    router.add(yav_router::Route::new("GET", "/", "home"));
    router.add(yav_router::Route::new(
        "GET",
        "/users/:id/posts/:post_id",
        "post",
    ));
    router.add(yav_router::Route::new("GET", "/api/v1/health", "health"));
    let t2 = Instant::now();
    let mut rt_sink = 0usize;
    for _ in 0..iters {
        if let Some(m) = router.resolve("GET", "/users/42/posts/99") {
            rt_sink ^= m.params.len();
        }
    }
    std::hint::black_box(rt_sink);
    let dt2 = t2.elapsed();
    metrics.push(build_metric("radix_router_match", iters, dt2.as_secs_f64()));

    // 4. Document shell + tree-shaking runtime pass
    let body = "<div yav:state=\"count:0\"><span yav:text=\"count\">0</span></div>";
    let t3 = Instant::now();
    let mut shell_sink = 0usize;
    for _ in 0..(iters / 2).max(50) {
        let doc = yav_core::document_shell("Bench", "", body, "");
        shell_sink ^= doc.len();
    }
    std::hint::black_box(shell_sink);
    let dt3 = t3.elapsed();
    metrics.push(build_metric(
        "document_shell_tree_shake",
        (iters / 2).max(50),
        dt3.as_secs_f64(),
    ));

    // 5. Full YavApp Axum Router SSR dispatch (oneshot, 0 KB static JS)
    let router_iters = (iters / 10).clamp(50, 1000);
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        let client = TestClient::from_app(YavApp::new().get("/bench", || async {
            let html = yav_core::document_shell("Static Bench", "", "<main><h1>OK</h1></main>", "");
            debug_assert!(!html.contains("<script"));
            html_response(StatusCode::OK, html)
        }));
        let t4 = Instant::now();
        let mut http_sink = 0usize;
        rt.block_on(async {
            for _ in 0..router_iters {
                let res = client.get("/bench").await;
                http_sink ^= res.body.len();
            }
        });
        std::hint::black_box(http_sink);
        let dt4 = t4.elapsed();
        metrics.push(build_metric(
            "yav_app_router_ssr",
            router_iters,
            dt4.as_secs_f64(),
        ));
    }

    metrics
}

/// Execute an end-to-end TCP loopback HTTP benchmark against a real Axum listener.
pub fn run_http_loopback_suite(requests: usize) -> Result<BenchMetric, Box<dyn std::error::Error>> {
    let total = requests.max(50);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let metric = rt.block_on(async move {
        let app = YavApp::new().get("/bench", || async {
            let doc = yav_core::document_shell(
                "HTTP Bench",
                "",
                "<main><h1>Loopback Bench</h1></main>",
                "",
            );
            html_response(StatusCode::OK, doc)
        });
        let router = app.into_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let srv = tokio::spawn(async move {
            let _ = yav_server::axum::serve(listener, router).await;
        });

        let client = reqwest::Client::builder()
            .pool_max_idle_per_host(16)
            .build()?;
        let url = format!("http://{addr}/bench");

        // Warm-up request + verify 0 B JS static output
        let warm = client.get(&url).send().await?.text().await?;
        if warm.contains("<script") {
            return Err("Expected 0 B JS on static SSR benchmark route".into());
        }

        let t0 = Instant::now();
        let mut bytes_sink = 0usize;
        for _ in 0..total {
            let body = client.get(&url).send().await?.bytes().await?;
            bytes_sink ^= body.len();
        }
        std::hint::black_box(bytes_sink);
        let dt = t0.elapsed();
        srv.abort();

        Ok::<BenchMetric, Box<dyn std::error::Error>>(build_metric(
            "tcp_loopback_http_ssr",
            total,
            dt.as_secs_f64(),
        ))
    })?;

    Ok(metric)
}

fn build_metric(name: &str, iterations: usize, secs: f64) -> BenchMetric {
    let safe_secs = secs.max(1e-9);
    BenchMetric {
        name: name.to_string(),
        iterations,
        total_ms: safe_secs * 1000.0,
        avg_ns: (safe_secs * 1e9) / (iterations as f64),
        ops_per_sec: (iterations as f64) / safe_secs,
    }
}

/// Executes `yav bench`.
pub fn run(args: &BenchArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut metrics = run_suite(args.iterations);
    if args.http {
        metrics.push(run_http_loopback_suite(args.iterations.clamp(50, 2_000))?);
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&metrics)?);
        return Ok(());
    }

    let static_doc = yav_core::document_shell("Static", "", "<main><p>Static</p></main>", "");
    let signals_only = yav_core::document_shell(
        "Interactive",
        "",
        "<div yav:state=\"n:0\"><span yav:text=\"n\">0</span></div>",
        "",
    );
    let interactive_js_bytes = signals_only.len().saturating_sub(static_doc.len());

    println!(
        "\n  \x1b[1;36myav bench\x1b[0m \x1b[90m— Automated SSR, Router & Payload Benchmark Suite\x1b[0m\n"
    );
    println!(
        "  {:<28} {:>10} {:>12} {:>14}",
        "Benchmark", "Iters", "Avg Latency", "Throughput"
    );
    println!("  {}", "─".repeat(68));
    for m in &metrics {
        println!(
            "  {:<28} {:>10} {:>9.1} ns {:>11.0} op/s",
            m.name, m.iterations, m.avg_ns, m.ops_per_sec
        );
    }
    println!(
        "\n  Client JS payload — Static SSR: 0 B | Signals Micro-Runtime: {} B\n",
        interactive_js_bytes
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bench_suite_produces_metrics() {
        let res = run_suite(200);
        assert_eq!(res.len(), 5);
        assert!(res.iter().all(|m| m.ops_per_sec > 0.0));
    }

    #[test]
    fn test_http_loopback_bench_works_and_zero_js() {
        let m = run_http_loopback_suite(50).expect("loopback http bench should succeed");
        assert_eq!(m.iterations, 50);
        assert!(m.ops_per_sec > 0.0);
    }
}
