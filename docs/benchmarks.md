# Reproducible Benchmarks Methodology

Yav.rs does not publish synthetic or unverified headline numbers. Use this guide
to run reproducible head-to-head benchmarks on your own hardware and record
every measurement alongside the exact toolchain and flags used.

## Built-In Micro-Benchmarks (`yav bench`)

Run SSR rendering, context-aware escaping, and Radix Trie routing benchmarks:

```bash
cargo run --release -p yav-cli -- bench
```

## Full-Stack HTTP Benchmarks (Yav.rs vs Alternatives)

Compare Yav.rs against plain Axum, Leptos, or Next.js on identical hardware:

1. **Build in release mode** (`cargo build --release --manifest-path examples/dashboard/Cargo.toml`).
2. **Record environment**: CPU model, core count, RAM, OS, `rustc --version`, and git SHA.
3. **Measure cold metrics**:
   - Compiled binary size (`ls -lh target/release/...`).
   - Total JavaScript bytes shipped on initial `GET /` (0 bytes for pure SSR routes).
   - Resident memory (RSS) at idle and under steady load.
4. **Measure throughput & tail latency** against `/`, `/healthz`, and a dynamic route (e.g. `/projects/alpha`) using a loopback load generator (`oha`, `wrk`, or `hey`) after a 5-second warmup:
   - Requests/sec (RPS)
   - TTFB `p50`, `p95`, and `p99`
   - Error rate (must be `0%`)
5. **Run browser checks** via `e2e/` (`npx playwright test`) to confirm zero console errors and strict CSP compliance alongside performance measurements.

## Suggested Reporting Table

| Framework | Binary / Bundle | JS Sent on `/` | Idle RSS | RPS (`GET /`) | p50 | p95 | p99 |
|---|---|---|---|---|---|---|---|
| Yav.rs (`--release`) | *(measure)* | 0 B (Zero-JS) | *(measure)* | *(measure)* | *(measure)* | *(measure)* | *(measure)* |
| Baseline Axum / Next.js | *(measure)* | *(measure)* | *(measure)* | *(measure)* | *(measure)* | *(measure)* | *(measure)* |
