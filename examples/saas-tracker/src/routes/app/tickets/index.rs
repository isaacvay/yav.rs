use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, parse_form, CurrentUser};
use crate::forms::CreateTicketForm;
use crate::models::create_ticket_with_audit;

pub async fn post(req: Request) -> Response {
    let Some(user) = CurrentUser::from_request(&req) else {
        return redirect("/login");
    };
    let db = db_from_req(&req);
    let form = match parse_form::<CreateTicketForm>(req).await {
        Ok(f) => f,
        Err(e) => {
            let enc = e.replace(' ', "+");
            return redirect(&format!("/app/board?error={enc}"));
        }
    };

    let priority = form.priority.as_deref().unwrap_or("Medium");
    let assignee = form
        .assignee
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&user.name);
    let estimate = form.estimate_hours.unwrap_or(4);

    match create_ticket_with_audit(
        db.as_ref(),
        &user.name,
        &form.title,
        "Created from SaaS workspace board.",
        priority,
        "todo",
        "z",
        assignee,
        estimate,
        false,
    ) {
        Ok(()) => redirect("/app/board?created=1"),
        Err(e) => {
            let enc = e.replace(' ', "+");
            redirect(&format!("/app/board?error={enc}"))
        }
    }
}
