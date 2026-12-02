use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{page_html, WorkspaceCtx};
use crate::layouts::*;

pub async fn get(req: Request) -> Response {
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let ticket_count = ctx.tickets.len();
    let kv_rows = vec![
        KeyValueRow::new("Active Plan", &ctx.user.plan),
        KeyValueRow::new(
            "Monthly Engineering Budget",
            format!("${}", ctx.project.monthly_budget_usd),
        ),
        KeyValueRow::new("Billing Contact", &ctx.user.email).monospace(true),
    ];

    let plans = vec![
        PricingPlan::new("Starter", "$0/mo")
            .price_yearly("$0/mo")
            .description("Free developer tier")
            .features(["Up to 50 issues", "SQLite embedded DB"])
            .cta("Baseline", "/app"),
        PricingPlan::new("Pro", "$29/mo")
            .price_yearly("$23/mo")
            .description("Active workspace tier")
            .highlighted(true)
            .features(["Unlimited boards & CSV/PDF", "GraphQL SSE subscriptions"])
            .cta("Active Plan", "/app/settings"),
        PricingPlan::new("Enterprise", "$149/mo")
            .price_yearly("$119/mo")
            .description("Dedicated cluster & SLA")
            .features(["Multi-region PostgreSQL", "ReBAC + Audit compliance"])
            .cta("Security Settings", "/app/settings"),
    ];

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app/billing"
            user={Some(ctx.user)}
            project={Some(ctx.project)}
            ticket_count={ticket_count}
            logs={ctx.logs}
            csrf_token={ctx.csrf}
        >
            <div class="space-y-6">
                <div class="space-y-1">
                    <h1 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                        "Plans & Billing"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">
                        "Toggle Monthly / Annual billing using Yav's CSP-safe reactive signals runtime."
                    </p>
                </div>
                <div class="saas-card p-6">
                    <KeyValueList rows={kv_rows} />
                </div>
                <PricingTable interactive={true} plans={plans} />
            </div>
        </WorkspaceLayout>
    };

    page_html(page, "Billing — Yav SaaS Tracker", StatusCode::OK)
}
