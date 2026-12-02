use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::db_from_req;
use crate::models::Ticket;

pub async fn get(req: Request) -> Response {
    let db = db_from_req(&req);
    let tickets = Ticket::count(db.as_ref()).unwrap_or(0);
    json_response(
        StatusCode::OK,
        &serde_json::json!({
            "status": "ok",
            "ok": db.health_check(),
            "tickets": tickets,
            "service": "saas-tracker",
        }),
    )
}
