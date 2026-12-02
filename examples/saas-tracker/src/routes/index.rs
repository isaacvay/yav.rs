use axum::extract::Request;
use yav::prelude::*;

use crate::auth::db_from_req;
use crate::components::{LandingHero, LandingHeroProps};
use crate::layouts::*;
use crate::models::load_workspace_snapshot;

pub async fn index(req: Request) -> yav::server::HtmlPage {
    let db = db_from_req(&req);
    let (project_name, accent_color, total_tickets) = match load_workspace_snapshot(db.as_ref()) {
        Ok((proj, tickets, _)) => (proj.name, proj.accent_color, tickets.len()),
        Err(_) => ("Yav Cloud Core".into(), "#4f46e5".into(), 0),
    };

    let page = rsx! {
        <AppLayout project_name={project_name} accent_color={accent_color}>
            <div class="max-w-7xl mx-auto px-6 py-12 sm:py-16 space-y-20">
                <LandingHero total_tickets={total_tickets} />

                <section class="grid grid-cols-1 md:grid-cols-3 gap-6">
                    <StatCard
                        title="Client JS (Landing)"
                        value="0 B"
                        description="Zero scripts emitted on pure SSR pages"
                        trend={Some(StatTrend {
                            value: "100%".into(),
                            label: Some("tree-shaken".into()),
                            direction: StatTrendDirection::Up,
                        })}
                    />
                    <StatCard
                        title="Active Tracked Issues"
                        value={total_tickets.to_string()}
                        description="Backed by SQLite + #[transactional]"
                    />
                    <StatCard
                        title="UI Component Library"
                        value="117+"
                        description="58 modules of Tailwind SSR widgets"
                    />
                </section>

                <section class="space-y-6">
                    <div class="text-center max-w-2xl mx-auto space-y-2">
                        <Badge variant="info" pill label="Enterprise Stack Included" />
                        <h2 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                            "Everything built in — no microservice sprawl"
                        </h2>
                        <p class="text-sm text-slate-600 dark:text-slate-400">
                            "Each module inside SaaS Tracker demonstrates real production primitives compiled into a single binary."
                        </p>
                    </div>
                    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-5">
                        <div class="saas-card p-5 space-y-2">
                            <span class="inline-block rounded-lg bg-indigo-50 dark:bg-indigo-950/60 px-2.5 py-1 text-xs font-mono font-semibold text-indigo-600 dark:text-indigo-400">"01 · Auth & CSRF"</span>
                            <h3 class="font-semibold text-slate-900 dark:text-white">"Encrypted Sessions"</h3>
                            <p class="text-xs leading-relaxed text-slate-600 dark:text-slate-400">
                                "Argon2id hashing, AEAD signed session cookies, HMAC CSRF guards, and typed FromFormData validation."
                            </p>
                        </div>
                        <div class="saas-card p-5 space-y-2">
                            <span class="inline-block rounded-lg bg-emerald-50 dark:bg-emerald-950/60 px-2.5 py-1 text-xs font-mono font-semibold text-emerald-600 dark:text-emerald-400">"02 · LexoRank Board"</span>
                            <h3 class="font-semibold text-slate-900 dark:text-white">"Drag & Drop Kanban"</h3>
                            <p class="text-xs leading-relaxed text-slate-600 dark:text-slate-400">
                                "Fractional LexoRank ordering persisted atomically across tickets and audit logs via #[transactional]."
                            </p>
                        </div>
                        <div class="saas-card p-5 space-y-2">
                            <span class="inline-block rounded-lg bg-amber-50 dark:bg-amber-950/60 px-2.5 py-1 text-xs font-mono font-semibold text-amber-600 dark:text-amber-400">"03 · Budget Sheet"</span>
                            <h3 class="font-semibold text-slate-900 dark:text-white">"Formula Spreadsheet"</h3>
                            <p class="text-xs leading-relaxed text-slate-600 dark:text-slate-400">
                                "Safe server + client SUM/AVG/arithmetic formula evaluation without eval(), plus RFC 4180 CSV & PDF 1.4 export."
                            </p>
                        </div>
                        <div class="saas-card p-5 space-y-2">
                            <span class="inline-block rounded-lg bg-cyan-50 dark:bg-cyan-950/60 px-2.5 py-1 text-xs font-mono font-semibold text-cyan-600 dark:text-cyan-400">"04 · Live GraphQL"</span>
                            <h3 class="font-semibold text-slate-900 dark:text-white">"Schema & SSE Feed"</h3>
                            <p class="text-xs leading-relaxed text-slate-600 dark:text-slate-400">
                                "Interactive GraphiQL endpoint backed live by SQLite queries and real-time Server-Sent Event subscriptions."
                            </p>
                        </div>
                    </div>
                </section>

                <section class="space-y-6">
                    <div class="text-center max-w-xl mx-auto space-y-2">
                        <h2 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                            "Simple, predictable plans"
                        </h2>
                        <p class="text-sm text-slate-600 dark:text-slate-400">
                            "Zero per-seat surprises. Upgrade cleanly as your engineering org scales."
                        </p>
                    </div>
                    <PricingTable
                        interactive={false}
                        plans={vec![
                            PricingPlan::new("Starter", "$0/mo")
                                .description("Solo developers & prototypes")
                                .features([
                                    "Unlimited static 0 B JS pages",
                                    "SQLite embedded adapter",
                                    "Community themes",
                                ])
                                .cta("Start Free", "/register"),
                            PricingPlan::new("Pro Team", "$29/mo")
                                .description("Growing Rust product teams")
                                .highlighted(true)
                                .features([
                                    "Kanban LexoRank + Spreadsheet",
                                    "Atomic #[transactional] workflows",
                                    "GraphQL SSE + CSV/PDF export",
                                ])
                                .cta("Launch Demo Workspace", "/login"),
                            PricingPlan::new("Enterprise", "$149/mo")
                                .description("Compliance, SSO & multi-region")
                                .features([
                                    "PostgreSQL pool + Moka cache",
                                    "Zanzibar ReBAC + Audit Logs",
                                    "OTLP & WebAuthn Passkeys",
                                ])
                                .cta("Sign In as Admin", "/login"),
                        ]}
                    />
                </section>
            </div>
        </AppLayout>
    };

    yav::server::HtmlPage::new(page)
        .title("Yav SaaS Tracker — Zero-WASM Full-Stack Rust Demo")
        .favicon("/public/favicon.svg")
}
