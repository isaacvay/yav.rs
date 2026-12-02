use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, CurrentUser};
use crate::models::Ticket;

pub async fn get(req: Request) -> Response {
    if CurrentUser::from_request(&req).is_none() {
        return redirect("/login");
    }
    let db = db_from_req(&req);
    let tickets = Ticket::find_all(db.as_ref(), Some(500), None).unwrap_or_default();
    let mut csv =
        CsvBuilder::new().headers(["ID", "Title", "Column", "Priority", "Assignee", "Hours"]);
    for t in tickets {
        csv = csv.row([
            t.id.to_string(),
            t.title,
            t.column_id,
            t.priority,
            t.assignee,
            t.estimate_hours.to_string(),
        ]);
    }
    csv_response("saas-issues.csv", &csv)
}
