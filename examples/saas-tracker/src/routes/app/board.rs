use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{flash_from_req, page_html, WorkspaceCtx};
use crate::components::*;
use crate::layouts::*;

pub async fn get(req: Request) -> Response {
    let flash = flash_from_req(&req);
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let mut todo_cards = Vec::new();
    let mut progress_cards = Vec::new();
    let mut done_cards = Vec::new();

    for t in &ctx.tickets {
        let card = KanbanCard::new(t.id.to_string(), format!("#{} {}", t.id, t.title), &t.rank)
            .tag(&t.priority)
            .assignee(&t.assignee);
        match t.column_id.as_str() {
            "in_progress" => progress_cards.push(card),
            "done" => done_cards.push(card),
            _ => todo_cards.push(card),
        }
    }

    let board = KanbanBoard::new("saas-kanban-board")
        .drop_url("/app/board_move")
        .column(KanbanColumn::new("todo", "Backlog").cards(todo_cards))
        .column(KanbanColumn::new("in_progress", "In Progress").cards(progress_cards))
        .column(KanbanColumn::new("done", "Done").cards(done_cards))
        .render();

    let assignee_default = ctx.user.name.clone();
    let ticket_count = ctx.tickets.len();
    let csrf_form = ctx.csrf.clone();

    let quick_list = if ctx.tickets.is_empty() {
        rsx! {
            <EmptyState
                title="No issues in this workspace yet"
                description="Use the form above to create your first tracked issue."
            />
        }
    } else {
        rsx! {
            <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
                {Node::Fragment(
                    ctx.tickets
                        .iter()
                        .map(|t| rsx! {
                            <TicketQuickCard
                                id={t.id}
                                title={t.title.clone()}
                                priority={t.priority.clone()}
                                estimate_hours={t.estimate_hours}
                            />
                        })
                        .collect()
                )}
            </div>
        }
    };

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app/board"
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
                        "Kanban Board"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">
                        "Drag cards between columns to persist LexoRank updates atomically in SQLite."
                    </p>
                </div>
                <input
                    type="search"
                    yav:filter=".kanban-quick-link"
                    placeholder="Quick filter tickets..."
                    class="w-full sm:w-64 rounded-xl border px-3.5 py-2 text-sm"
                />
            </div>

            <form
                method="post"
                action="/app/tickets"
                class="saas-card p-5 grid grid-cols-1 md:grid-cols-6 gap-3 items-end"
            >
                {csrf_field(&csrf_form)}
                <div class="md:col-span-2 space-y-1">
                    <label class="block text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">"Issue Title"</label>
                    <input type="text" name="title" placeholder="Implement OAuth PKCE flow..." required class="w-full rounded-xl border px-3 py-2 text-sm" />
                </div>
                <div class="space-y-1">
                    <label class="block text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">"Priority"</label>
                    <select name="priority" class="w-full rounded-xl border px-3 py-2 text-sm">
                        <option value="Medium">"Medium"</option>
                        <option value="High">"High"</option>
                        <option value="Urgent">"Urgent"</option>
                        <option value="Low">"Low"</option>
                    </select>
                </div>
                <div class="space-y-1">
                    <label class="block text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">"Assignee"</label>
                    <input type="text" name="assignee" value={assignee_default} class="w-full rounded-xl border px-3 py-2 text-sm" />
                </div>
                <div class="space-y-1">
                    <label class="block text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">"Estimate (h)"</label>
                    <input type="number" name="estimate_hours" value="4" min="1" max="100" class="w-full rounded-xl border px-3 py-2 text-sm" />
                </div>
                <Button btn_type="submit" variant="primary" label="+ Create Issue" class="w-full justify-center" />
            </form>

            <div class="saas-kanban-wrap">
                {board}
            </div>

            <section class="space-y-3">
                <div class="flex items-center justify-between">
                    <h2 class="text-sm font-semibold text-slate-700 dark:text-slate-200">"Open Issue Details & Comments"</h2>
                    <span class="text-xs font-mono text-slate-400">{format!("{ticket_count} issues")}</span>
                </div>
                {quick_list}
            </section>
        </WorkspaceLayout>
    };

    page_html(page, "Kanban Board — Yav SaaS Tracker", StatusCode::OK)
}
