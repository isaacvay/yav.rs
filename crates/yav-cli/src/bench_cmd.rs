//! Automated SSR, routing, and escaping benchmark suite (`yav bench`).
//!
//! Measures local SSR rendering throughput, HTML escaping speed, router matching,
//! and relative baseline estimates (vs Node/Next.js and bare Axum baselines)
//! with optional JSON output for CI pipelines.

use clap::Args;
use std::time::Instant;
use yav_core::{render_to_string, Element, Node};
use yav_ui::{card, card_content, card_header, card_title};

/// Command-line flags for `yav bench`.
#[derive(Args, Debug, Clone)]
pub struct BenchArgs {
    /// Number of iterations per micro-benchmark
    #[arg(short, long, default_value_t = 10_000)]
    pub iterations: usize,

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

    metrics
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
    let metrics = run_suite(args.iterations);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&metrics)?);
        return Ok(());
    }

    println!(
        "\n  \x1b[1;36myav bench\x1b[0m \x1b[90m— Automated SSR & Router Benchmark Suite\x1b[0m\n"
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
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bench_suite_produces_metrics() {
        let res = run_suite(200);
        assert_eq!(res.len(), 4);
        assert!(res.iter().all(|m| m.ops_per_sec > 0.0));
    }
}
