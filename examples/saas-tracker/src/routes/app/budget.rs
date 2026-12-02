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

    let mut sheet = Spreadsheet::new("sprint-budget-sheet", 4, 7)
        .set_cell("A1", "Ticket")
        .set_cell("B1", "Hours")
        .set_cell("C1", "RateUSD")
        .set_cell("D1", "CostUSD");

    for (idx, t) in ctx.tickets.iter().take(4).enumerate() {
        let row = idx + 2;
        sheet = sheet
            .set_cell(format!("A{row}"), format!("#{}", t.id))
            .set_cell(format!("B{row}"), t.estimate_hours.to_string())
            .set_cell(format!("C{row}"), "120")
            .set_cell(format!("D{row}"), format!("=B{row}*C{row}"));
    }
    sheet = sheet
        .set_cell("A6", "TOTAL")
        .set_cell("B6", "=SUM(B2:B5)")
        .set_cell("D6", "=SUM(D2:D5)");

    let total_calc = sheet.evaluate_cell("D6");
    let sheet_node = sheet.render();
    let ticket_count = ctx.tickets.len();
    let summary = format!(
        "Edit Hours (B2..B5) or Rate (C2..C5) live in the browser — evaluated server-side and client-side without eval(). Estimated cost: ${total_calc}"
    );

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app/budget"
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
                        "Interactive Sprint Budget Spreadsheet"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">{summary}</p>
                </div>
                <Badge variant="success" pill label={Some(format!("Server Est: ${total_calc}"))} />
            </div>

            <div class="saas-sheet-wrap overflow-x-auto">
                {sheet_node}
            </div>
        </WorkspaceLayout>
    };

    page_html(page, "Sprint Budget — Yav SaaS Tracker", StatusCode::OK)
}
