use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, parse_form, CurrentUser};
use crate::forms::DeleteTicketForm;
use crate::models::delete_ticket_with_audit;

pub async fn post(req: Request) -> Response {
    let Some(user) = CurrentUser::from_request(&req) else {
        return redirect("/login");
    };
    let db = db_from_req(&req);
    let form = match parse_form::<DeleteTicketForm>(req).await {
        Ok(f) => f,
        Err(e) => return html_response(StatusCode::BAD_REQUEST, escape_html(&e)),
    };

    match delete_ticket_with_audit(db.as_ref(), &user.name, form.id) {
        Ok(()) => redirect("/app/board"),
        Err(e) => html_response(StatusCode::NOT_FOUND, escape_html(&e)),
    }
}
