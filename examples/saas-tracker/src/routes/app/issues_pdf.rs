use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, CurrentUser};
use crate::models::Ticket;

pub async fn get(req: Request) -> Response {
    if CurrentUser::from_request(&req).is_none() {
        return redirect("/login");
    }
    let db = db_from_req(&req);
    let tickets = Ticket::find_all(db.as_ref(), Some(100), None).unwrap_or_default();
    let mut doc = PdfDocument::new("Yav Cloud — Sprint Issues Report")
        .subtitle("Generated purely in Rust via yav-server PdfDocument")
        .meta("Total Issues", tickets.len().to_string());
    doc.table_headers = Some([
        "Issue".into(),
        "Hours".into(),
        "Priority".into(),
        "Stage".into(),
    ]);
    for t in &tickets {
        doc.table_rows.push(PdfTableRow {
            label: format!("#{} {}", t.id, t.title),
            quantity: format!("{}h", t.estimate_hours),
            unit_price: t.priority.clone(),
            total: t.column_id.clone(),
        });
    }
    pdf_response("sprint-report.pdf", &doc)
}
