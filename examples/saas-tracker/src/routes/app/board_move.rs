use axum::{body::to_bytes, extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, CurrentUser};
use crate::models::move_ticket_with_audit;

pub async fn post(req: Request) -> Response {
    let Some(user) = CurrentUser::from_request(&req) else {
        return json_response(
            StatusCode::UNAUTHORIZED,
            &serde_json::json!({ "error": "authentication required" }),
        );
    };
    let db = db_from_req(&req);
    let bytes = to_bytes(req.into_body(), 64 * 1024)
        .await
        .unwrap_or_default();
    let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let card_id = payload["cardId"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let column_id = payload["columnId"].as_str().unwrap_or("todo");
    let rank = payload["rank"].as_str().unwrap_or("u");

    match move_ticket_with_audit(db.as_ref(), &user.name, card_id, column_id, rank) {
        Ok(()) => json_response(StatusCode::OK, &serde_json::json!({ "updated": true })),
        Err(e) => json_response(
            StatusCode::NOT_FOUND,
            &serde_json::json!({ "updated": false, "error": e }),
        ),
    }
}
