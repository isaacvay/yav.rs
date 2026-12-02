use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{flash_from_req, page_html, WorkspaceCtx};
use crate::layouts::*;
use crate::models::{Ticket, TicketComment};

pub async fn _id_(req: Request) -> Response {
    let flash = flash_from_req(&req);
    let rctx = RouteContext::from_request(&req);
    let ticket_id = rctx
        .param("id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let Ok(Some(ticket)) = Ticket::find_by_id(ctx.db.as_ref(), ticket_id) else {
        return not_found();
    };
    let comments = TicketComment::select()
        .where_param("ticket_id", ticket_id)
        .fetch_all(ctx.db.as_ref())
        .unwrap_or_default();

    let details_rows = vec![
        KeyValueRow::new("Ticket ID", format!("#{}", ticket.id)).monospace(true),
        KeyValueRow::new("Status Column", &ticket.column_id),
        KeyValueRow::new("Priority", &ticket.priority),
        KeyValueRow::new("Assignee", &ticket.assignee),
        KeyValueRow::new("Estimate", format!("{}h", ticket.estimate_hours)),
        KeyValueRow::new("LexoRank", &ticket.rank).monospace(true),
    ];

    let mut tl = timeline("ticket-comments-tl");
    for c in &comments {
        tl = tl.item(
            TimelineItem::new(c.id.to_string(), &c.author, &c.created_at).description(&c.body),
        );
    }

    let heading = format!("#{} {}", ticket.id, ticket.title);
    let comment_heading = format!("Discussion ({})", comments.len());
    let tid_str = ticket.id.to_string();
    let ticket_count = ctx.tickets.len();
    let csrf_del = ctx.csrf.clone();
    let csrf_comment = ctx.csrf.clone();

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
                    <a href="/app/board" class="text-xs font-semibold text-indigo-600 dark:text-indigo-400 hover:underline">
                        "← Back to Kanban Board"
                    </a>
                    <h1 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">{heading}</h1>
                </div>
                <form method="post" action="/app/tickets/delete">
                    {csrf_field(&csrf_del)}
                    <input type="hidden" name="id" value={tid_str.clone()} />
                    <Button btn_type="submit" variant="danger" size="sm" label="Delete Ticket" />
                </form>
            </div>

            <div class="saas-card p-6 space-y-5">
                <p class="text-sm text-slate-600 dark:text-slate-300 leading-relaxed">{ticket.description}</p>
                <KeyValueList rows={details_rows} />
            </div>

            <section class="saas-card p-6 space-y-5">
                <h2 class="text-lg font-semibold text-slate-900 dark:text-white">{comment_heading}</h2>
                <form method="post" action="/app/tickets/comment" class="flex flex-col sm:flex-row gap-3">
                    {csrf_field(&csrf_comment)}
                    <input type="hidden" name="ticket_id" value={tid_str} />
                    <input type="text" name="body" placeholder="Write a status update or review comment..." required class="flex-1 rounded-xl border px-3.5 py-2.5 text-sm" />
                    <Button btn_type="submit" variant="primary" label="Post Comment" />
                </form>
                {tl.render()}
            </section>
        </WorkspaceLayout>
    };

    page_html(
        page,
        format!("{} — Yav SaaS Tracker", ticket.title),
        StatusCode::OK,
    )
}
