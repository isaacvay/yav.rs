use crate::layouts::*;
use axum::extract::Request;
use yav::prelude::*;

/// Custom 404 Not Found fallback page.
pub async fn not_found(_req: Request) -> yav::server::HtmlPage {
    let page = rsx! {
        <AppLayout>
            <div class="w-full max-w-md text-center space-y-6">
                <div class="inline-flex items-center gap-4 font-mono">
                    <span class="text-2xl font-bold text-oxide pr-4 border-r border-rule">"404"</span>
                    <span class="text-sm text-paper-2">"This page could not be found."</span>
                </div>

                <div>
                    <a href="/" class="btn btn-line">
                        <span>"← Back to Home"</span>
                    </a>
                </div>
            </div>
        </AppLayout>
    };

    yav::server::HtmlPage::new(page)
        .status(axum::http::StatusCode::NOT_FOUND)
        .title("404 — Page Not Found | Yav")
        .favicon("/public/favicon.svg")
}
