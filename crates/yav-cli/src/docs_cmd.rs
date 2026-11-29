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
    alert, badge, button, card, card_content, card_header, card_title, code_playground,
    progress_bar, AlertVariant, BadgeVariant, ButtonVariant,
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
    let btn_destructive = render_to_string(
        &button("Delete")
            .variant(ButtonVariant::Danger)
            .render(),
    );
    let badge_ok = render_to_string(
        &badge("v0.2.0 Stable")
            .variant(BadgeVariant::Success)
            .render(),
    );
    let alert_node = render_to_string(
        &alert()
            .message("Interactive UI Gallery rendered with compiled yav-ui components.")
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
    let playground = render_to_string(
        &code_playground("docs-rsx-playground")
            .title("Interactive RSX Playground")
            .language("rust")
            .code("rsx! {\n  <div class=\"p-6 rounded-xl bg-indigo-600 text-white\">\n    <h1>\"Hello from Yav.rs!\"</h1>\n  </div>\n}")
            .render(),
    );

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Yav.rs — Interactive Documentation &amp; Component Gallery</title>
<style>
  body {{ font-family: system-ui, -apple-system, sans-serif; margin: 0; background: #0f172a; color: #e2e8f0; }}
  .wrap {{ max-width: 1100px; margin: 0 auto; padding: 2rem; }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 1.5rem; margin-top: 1.5rem; }}
  .panel {{ background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 1.5rem; }}
  h1 {{ font-size: 2rem; margin: 0 0 0.5rem 0; }}
  h2 {{ font-size: 1.15rem; color: #93c5fd; margin-top: 0; }}
  .row {{ display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }}
  textarea {{ width: 100%; min-height: 120px; background: #020617; color: #f8fafc; border: 1px solid #334155; border-radius: 8px; padding: 0.75rem; font-family: monospace; }}
  iframe {{ width: 100%; height: 140px; border: 1px solid #334155; border-radius: 8px; background: #fff; margin-top: 0.75rem; }}
  code {{ background: #020617; padding: 0.15rem 0.4rem; border-radius: 4px; font-size: 0.9em; }}
</style>
</head>
<body>
<div class="wrap">
  <div class="row" style="justify-content: space-between;">
    <div>
      <h1>⚡ Yav.rs Interactive Docs</h1>
      <p style="color:#94a3b8;margin:0;">Component Storybook Gallery, RSX Live Playground &amp; Guides</p>
    </div>
    <div>{badge_ok}</div>
  </div>

  <div style="margin-top:1.5rem;">{alert_node}</div>

  <div class="grid">
    <div class="panel">
      <h2>1. Buttons &amp; Variants</h2>
      <div class="row">{btn_primary} {btn_secondary} {btn_destructive}</div>
    </div>
    <div class="panel">
      <h2>2. Card &amp; Progress</h2>
      {sample_card}
      <div style="margin-top:1rem;">{progress_node}</div>
    </div>
  </div>

  <div class="panel" style="margin-top:1.5rem;">
    <h2>3. Live HTML / RSX Snippet Previewer</h2>
    <p style="color:#94a3b8;font-size:0.9rem;">Edit markup below to preview output immediately in an isolated sandbox:</p>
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
    <h2>4. RSX Code Playground</h2>
    {playground}
  </div>

  <div class="panel" style="margin-top:1.5rem;">
    <h2>5. Guided Quick-Start Tutorials</h2>
    <ol style="line-height:1.8;color:#cbd5e1;">
      <li>Scaffold a project: <code>yav new my-app</code></li>
      <li>Start HMR dev server: <code>yav dev</code></li>
      <li>Add a CRUD admin dashboard: <code>yav generate admin</code></li>
      <li>Run tests &amp; benchmarks: <code>yav test</code> / <code>yav bench</code></li>
      <li>Deploy with Docker or Fly.io: <code>yav deploy docker</code></li>
    </ol>
  </div>
</div>
</body>
</html>"#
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
        assert!(html.contains("Interactive RSX Playground"));
        assert!(html.contains("Primary Action"));
    }
}
