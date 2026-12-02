use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{page_html, WorkspaceCtx};
use crate::layouts::*;

pub async fn index(req: Request) -> Response {
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let todo_cnt = ctx.tickets.iter().filter(|t| t.column_id == "todo").count();
    let prog_cnt = ctx
        .tickets
        .iter()
        .filter(|t| t.column_id == "in_progress")
        .count();
    let done_cnt = ctx.tickets.iter().filter(|t| t.column_id == "done").count();
    let total_hours: i64 = ctx.tickets.iter().map(|t| t.estimate_hours).sum();

    let urgent_cnt = ctx
        .tickets
        .iter()
        .filter(|t| t.priority == "Urgent")
        .count();
    let high_cnt = ctx.tickets.iter().filter(|t| t.priority == "High").count();
    let med_cnt = ctx
        .tickets
        .iter()
        .filter(|t| t.priority == "Medium")
        .count();
    let low_cnt = ctx.tickets.iter().filter(|t| t.priority == "Low").count();

    let bar_data = vec![
        ChartPoint::new("Backlog", todo_cnt as f64),
        ChartPoint::new("In Progress", prog_cnt as f64),
        ChartPoint::new("Done", done_cnt as f64),
    ];
    let donut_data = vec![
        ChartPoint::new("Urgent", urgent_cnt.max(1) as f64),
        ChartPoint::new("High", high_cnt.max(1) as f64),
        ChartPoint::new("Medium", med_cnt.max(1) as f64),
        ChartPoint::new("Low", low_cnt.max(1) as f64),
    ];
    let activity_events: Vec<ActivityEvent> = ctx
        .logs
        .iter()
        .rev()
        .take(6)
        .map(|e| ActivityEvent::new(&e.actor, &e.action, &e.target, &e.created_at))
        .collect();

    let proj_desc = format!(
        "Live SQLite metrics, sprint velocity & audit trail for {}",
        ctx.project.name
    );
    let ticket_count = ctx.tickets.len();

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app"
            user={Some(ctx.user)}
            project={Some(ctx.project)}
            ticket_count={ticket_count}
            logs={ctx.logs}
            csrf_token={ctx.csrf}
        >
            <div class="flex flex-wrap items-center justify-between gap-4">
                <div class="space-y-1">
                    <h1 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                        "Workspace Overview"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">{proj_desc}</p>
                </div>
                <div class="flex flex-wrap items-center gap-3">
                    <Countdown days={4} hours={11} minutes={22} seconds={0} label="Sprint Ends" />
                    <Button href="/app/board" variant="primary" size="sm" label="+ New Issue" />
                </div>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
                <StatCard
                    title="Backlog"
                    value={todo_cnt.to_string()}
                    description="Queued for next sprint"
                />
                <StatCard
                    title="In Progress"
                    value={prog_cnt.to_string()}
                    trend={Some(StatTrend {
                        value: "+2".into(),
                        label: Some("this week".into()),
                        direction: StatTrendDirection::Up,
                    })}
                />
                <StatCard
                    title="Shipped"
                    value={done_cnt.to_string()}
                    trend={Some(StatTrend {
                        value: "100%".into(),
                        label: Some("on-time SLA".into()),
                        direction: StatTrendDirection::Up,
                    })}
                />
                <StatCard
                    title="Sprint Effort"
                    value={format!("{total_hours}h")}
                    description="Calculated live from SQLite"
                />
            </div>

            <div class="grid grid-cols-1 lg:grid-cols-3 gap-6">
                <div class="lg:col-span-2 saas-card p-6 space-y-4 overflow-hidden">
                    <div class="flex items-center justify-between gap-4">
                        <div>
                            <h2 class="font-semibold text-base text-slate-900 dark:text-white">"Issues by Workflow Stage"</h2>
                            <p class="text-xs text-slate-500 dark:text-slate-400">"Velocity trend & stage distribution"</p>
                        </div>
                        <Sparkline values={vec![12.0, 18.0, 15.0, 24.0, 31.0, 42.0]} />
                    </div>
                    <BarChart data={bar_data} />
                </div>
                <div class="saas-card p-6 space-y-5 overflow-hidden">
                    <div>
                        <h2 class="font-semibold text-base text-slate-900 dark:text-white">"Priority Mix & Quotas"</h2>
                        <p class="text-xs text-slate-500 dark:text-slate-400">"Live capacity thresholds"</p>
                    </div>
                    <DonutChart data={donut_data} />
                    <div class="space-y-3 pt-2 border-t border-slate-200 dark:border-slate-800">
                        <QuotaBar label="Active Issues Quota" used={ticket_count as u64} limit={50} unit="issues" />
                        <QuotaBar label="Sprint Hours Capacity" used={total_hours.max(0) as u64} limit={60} unit="hrs" />
                    </div>
                </div>
            </div>

            <section class="saas-card p-6 space-y-4">
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <div>
                        <h2 class="font-semibold text-base text-slate-900 dark:text-white">"Transactional Activity Stream"</h2>
                        <p class="text-xs text-slate-500 dark:text-slate-400">"Persisted atomically in SQLite `audit_logs` via `#[transactional]`"</p>
                    </div>
                    <div class="flex items-center gap-2">
                        <Button href="/app/issues" variant="outline" size="sm" label="All Issues & Export" />
                        <Button href="/app/board" variant="primary" size="sm" label="Open Kanban →" />
                    </div>
                </div>
                <ActivityFeed events={activity_events} />
            </section>
        </WorkspaceLayout>
    };

    page_html(page, "Overview — Yav SaaS Tracker", StatusCode::OK)
}
