//! Interactive documentation & Storybook-like component gallery (`yav docs --serve`).
//!
//! Serves a local documentation site featuring:
//! - Interactive RSX / HTML live preview playground
//! - Rendered gallery of core `yav-ui` components and variants
//! - Quick-start tutorials and CLI reference

use clap::Args;
use yav_core::{render_to_string, Component};
use yav_server::{html_response, StatusCode, YavApp};
use yav_ui::{
    alert, badge, bar_chart, button, card, card_content, card_header, card_title, code_playground,
    progress_bar, stat_card, stepper, timeline, AlertVariant, BadgeVariant, ButtonVariant,
    ChartPoint, KanbanBoard, KanbanCard, KanbanColumn, StepItem, StepStatus, TimelineItem,
};

/// Command-line flags for `yav docs`.
#[derive(Args, Debug, Clone)]
pub struct DocsArgs {
    /// Start the interactive local documentation server
    #[arg(long)]
    pub serve: bool,

    /// Port to bind the documentation server to
    #[arg(short, long, default_value_t = 4000)]
    pub port: u16,
}

/// Render the interactive Storybook + RSX Playground HTML document.
pub fn render_docs_html() -> String {
    let btn_primary = render_to_string(
        &button("Primary Action")
            .variant(ButtonVariant::Primary)
            .render(),
    );
    let btn_secondary = render_to_string(
        &button("Secondary")
            .variant(ButtonVariant::Secondary)
            .render(),
    );
    let btn_destructive =
        render_to_string(&button("Delete").variant(ButtonVariant::Danger).render());
    let badge_ok = render_to_string(
        &badge(concat!("v", env!("CARGO_PKG_VERSION"), " Stable"))
            .variant(BadgeVariant::Success)
            .render(),
    );
    let alert_node = render_to_string(
        &alert()
            .message("Interactive UI Gallery rendered with compiled yav-ui components and tree-shaken micro-runtimes.")
            .variant(AlertVariant::Primary)
            .render(),
    );
    let progress_node = render_to_string(&progress_bar(72.0).render());
    let sample_card = render_to_string(
        &card()
            .child(card_header().child(card_title("Card Component")))
            .child(card_content().child(yav_core::Node::text("Zero-JS Tailwind styled card.")))
            .render(),
    );
    let kpi_node = render_to_string(
        &stat_card("SSR Throughput", "124.5k req/s")
            .trend_up("+14%", "vs last release")
            .description("Axum 0.8 + Zero-Clone VDOM")
            .render(),
    );
    let chart_node = render_to_string(
        &bar_chart(vec![
            ChartPoint::new("Static 0KB JS", 124.0),
            ChartPoint::new("Islands", 98.0),
            ChartPoint::new("Streaming", 86.0),
        ])
        .render(),
    );
    let stepper_node = render_to_string(
        &stepper()
            .steps([
                StepItem::new("Scaffold")
                    .description("yav new")
                    .status(StepStatus::Complete),
                StepItem::new("Build UI")
                    .description("rsx! + yav-ui")
                    .status(StepStatus::Current),
                StepItem::new("Ship Binary")
                    .description("yav build")
                    .status(StepStatus::Upcoming),
            ])
            .render(),
    );
    let timeline_node = render_to_string(
        &timeline("docs-timeline")
            .item(TimelineItem::new("t1", "Route compiled", "0.2ms"))
            .item(TimelineItem::new(
                "t2",
                "Runtime tree-shaken",
                "0 KB static",
            ))
            .render(),
    );
    let kanban_node = render_to_string(
        &KanbanBoard::new("docs-kanban")
            .column(
                KanbanColumn::new("todo", "Backlog")
                    .card(KanbanCard::new("k1", "Wire SQLite Model", "a").tag("ORM")),
            )
            .column(
                KanbanColumn::new("done", "Ready")
                    .card(KanbanCard::new("k2", "0 KB Static Shell", "b").tag("Core")),
            )
            .render(),
    );
    let playground = render_to_string(
        &code_playground("docs-rsx-playground")
            .title("Interactive RSX Reference Snippet (compile live with `yav dev`)")
            .language("rust")
            .code("rsx! {\n  <div class=\"p-6 rounded-xl bg-indigo-600 text-white\">\n    <h1>\"Hello from Yav.rs!\"</h1>\n  </div>\n}")
            .render(),
    );

    let head = r#"<style>
  body { font-family: system-ui, -apple-system, sans-serif; margin: 0; background: #0f172a; color: #e2e8f0; }
  .wrap { max-width: 1120px; margin: 0 auto; padding: 2rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(310px, 1fr)); gap: 1.5rem; margin-top: 1.5rem; }
  .panel { background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 1.5rem; }
  h1 { font-size: 2rem; margin: 0 0 0.5rem 0; }
  h2 { font-size: 1.15rem; color: #93c5fd; margin-top: 0; }
  .row { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }
  input[type="search"], textarea { width: 100%; background: #020617; color: #f8fafc; border: 1px solid #334155; border-radius: 8px; padding: 0.75rem; font-family: monospace; box-sizing: border-box; }
  textarea { min-height: 120px; }
  iframe { width: 100%; height: 140px; border: 1px solid #334155; border-radius: 8px; background: #fff; margin-top: 0.75rem; }
  code { background: #020617; padding: 0.15rem 0.4rem; border-radius: 4px; font-size: 0.9em; }
</style>"#;

    let body = format!(
        r#"<div class="wrap">
  <div class="row" style="justify-content: space-between;">
    <div>
      <h1>Yav.rs Interactive Docs &amp; Component Gallery</h1>
      <p style="color:#94a3b8;margin:0;">Compiled <code>yav-ui</code> showcase, tree-shaken micro-runtimes &amp; sandboxed HTML live previewer</p>
    </div>
    <div>{badge_ok}</div>
  </div>

  <div style="margin-top:1.5rem;">{alert_node}</div>

  <div style="margin-top:1.25rem;">
    <input type="search" yav:filter=".gallery-item" placeholder="Filter components (buttons, kpi, chart, stepper, timeline, kanban)..." />
  </div>

  <div class="grid">
    <div class="panel gallery-item" data-filter="buttons primary secondary danger">
      <h2>1. Buttons &amp; Variants</h2>
      <div class="row">{btn_primary} {btn_secondary} {btn_destructive}</div>
    </div>
    <div class="panel gallery-item" data-filter="card progress">
      <h2>2. Card &amp; Progress</h2>
      {sample_card}
      <div style="margin-top:1rem;">{progress_node}</div>
    </div>
    <div class="panel gallery-item" data-filter="kpi stat card metrics">
      <h2>3. StatCard KPI</h2>
      {kpi_node}
    </div>
    <div class="panel gallery-item" data-filter="chart bar analytics svg">
      <h2>4. Vector Bar Chart</h2>
      {chart_node}
    </div>
    <div class="panel gallery-item" data-filter="stepper workflow">
      <h2>5. Stepper</h2>
      {stepper_node}
    </div>
    <div class="panel gallery-item" data-filter="timeline audit">
      <h2>6. Timeline</h2>
      {timeline_node}
    </div>
  </div>

  <div class="panel gallery-item" data-filter="kanban drag drop lexorank" style="margin-top:1.5rem;">
    <h2>7. Kanban Board (Drag &amp; Drop with LexoRank)</h2>
    {kanban_node}
  </div>

  <div class="panel" style="margin-top:1.5rem;">
    <h2>8. Live HTML Sandbox Previewer</h2>
    <p style="color:#94a3b8;font-size:0.9rem;">Edit HTML below to preview output immediately in an isolated <code>&lt;iframe sandbox&gt;</code>:</p>
    <textarea id="live-html-src">&lt;div style="font-family:sans-serif;padding:16px;"&gt;
  &lt;h2 style="margin:0 0 8px 0;color:#4f46e5;"&gt;Hello Yav.rs&lt;/h2&gt;
  &lt;p style="margin:0;color:#334155;"&gt;Live interactive documentation preview.&lt;/p&gt;
&lt;/div&gt;</textarea>
    <iframe id="live-html-out" sandbox></iframe>
    <script>
      (function(){{
        var ta = document.getElementById('live-html-src');
        var frame = document.getElementById('live-html-out');
        function sync(){{ frame.srcdoc = ta.value; }}
        ta.addEventListener('input', sync);
        sync();
      }})();
    </script>
  </div>

  <div class="panel" style="margin-top:1.5rem;">
    <h2>9. RSX Snippet Reference</h2>
    {playground}
  </div>

  <div class="panel" style="margin-top:1.5rem;">
    <h2>10. Guided Quick-Start CLI</h2>
    <ol style="line-height:1.8;color:#cbd5e1;">
      <li>Scaffold a project: <code>yav new my-app</code></li>
      <li>Start dev server: <code>yav dev</code></li>
      <li>Add a CRUD admin dashboard: <code>yav generate admin</code></li>
      <li>Run tests &amp; benchmarks: <code>yav test</code> / <code>yav bench</code></li>
      <li>Build production release / static SEO export: <code>yav build</code> / <code>yav export --output dist</code></li>
      <li>Preview static bundle locally: <code>yav preview --dir dist</code></li>
    </ol>
  </div>
</div>"#
    );

    yav_core::document_shell(
        "Yav.rs — Interactive Documentation & Component Gallery",
        head,
        &body,
        "",
    )
}

/// Executes `yav docs`.
pub async fn run(args: &DocsArgs) -> Result<(), Box<dyn std::error::Error>> {
    if !args.serve {
        println!("\n  \x1b[1;36myav docs\x1b[0m — Yav Interactive Documentation");
        println!("  Run `yav docs --serve` (or `yav docs --serve --port 4000`) to launch the local Storybook & Playground.");
        println!("  Online docs: https://docs.rs/yav\n");
        return Ok(());
    }

    let html = render_docs_html();
    println!(
        "\n  \x1b[1;36myav docs\x1b[0m serving interactive gallery at \x1b[1;32mhttp://127.0.0.1:{}\x1b[0m\n",
        args.port
    );

    let app = YavApp::new()
        .host("127.0.0.1")
        .port(args.port)
        .get("/", move |_req| {
            let page = html.clone();
            async move { html_response(StatusCode::OK, page) }
        });

    app.serve().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_docs_html_contains_gallery_and_playground() {
        let html = render_docs_html();
        assert!(html.contains("Yav.rs Interactive Docs"));
        assert!(html.contains("Interactive RSX Reference Snippet"));
        assert!(html.contains("Primary Action"));
        assert!(html.contains("yav-kanban"));
        assert!(html.contains("id=\"yav-micro-actions\""));
        assert!(html.contains("id=\"yav-signals-runtime\""));
    }
}
