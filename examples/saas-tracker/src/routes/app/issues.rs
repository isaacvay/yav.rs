use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{flash_from_req, page_html, WorkspaceCtx};
use crate::layouts::*;

pub async fn get(req: Request) -> Response {
    let flash = flash_from_req(&req);
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let cols = vec![
        DataGridColumn::new("id", "ID").sortable(true),
        DataGridColumn::new("title", "Title").sortable(true),
        DataGridColumn::new("column", "Stage").sortable(true),
        DataGridColumn::new("priority", "Priority").sortable(true),
        DataGridColumn::new("assignee", "Owner").sortable(true),
        DataGridColumn::new("hours", "Est (h)").sortable(true),
    ];
    let rows: Vec<Vec<String>> = ctx
        .tickets
        .iter()
        .map(|t| {
            vec![
                format!("#{}", t.id),
                t.title.clone(),
                t.column_id.clone(),
                t.priority.clone(),
                t.assignee.clone(),
                format!("{}h", t.estimate_hours),
            ]
        })
        .collect();

    let ticket_count = ctx.tickets.len();
    let project_node = TreeNode::new(&ctx.project.name)
        .badge("SQLite")
        .open(true)
        .child(TreeNode::new("Core SSR Engine").badge("0 B JS"))
        .child(TreeNode::new("ORM & Transactions").badge("sqlx"))
        .child(TreeNode::new("GraphQL & SSE").badge("live"));

    let grid_section = if rows.is_empty() {
        rsx! {
            <EmptyState
                title="No issues recorded yet"
                description="Create an issue from the Kanban board to populate reports and exports."
            />
        }
    } else {
        rsx! {
            <DataGrid
                id={Some("saas-issues-grid".into())}
                columns={cols}
                rows={rows}
                searchable={Some(true)}
            />
        }
    };

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app/issues"
            user={Some(ctx.user)}
            project={Some(ctx.project)}
            ticket_count={ticket_count}
            logs={ctx.logs}
            csrf_token={ctx.csrf}
            flash={flash}
        >
            <div class="flex flex-wrap items-center justify-between gap-4">
                <div class="space-y-1">
                    <h1 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                        "All Issues & Reports"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">
                        "Searchable DataGrid, architecture tree & RFC 4180 CSV / Vector PDF 1.4 export"
                    </p>
                </div>
                <SplitButton
                    id="issues-export-split"
                    primary_label="Export CSV"
                    primary_href="/app/issues_csv"
                    actions={vec![SplitAction::new("Export Vector PDF", "/app/issues_pdf")]}
                />
            </div>

            <div class="grid grid-cols-1 lg:grid-cols-4 gap-6 items-start">
                <div class="lg:col-span-3 overflow-x-auto">
                    {grid_section}
                </div>
                <div class="space-y-2.5">
                    <h2 class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 px-1">
                        "Module Explorer"
                    </h2>
                    <TreeView nodes={vec![project_node]} />
                </div>
            </div>
        </WorkspaceLayout>
    };

    page_html(page, "Issues & Export — Yav SaaS Tracker", StatusCode::OK)
}
