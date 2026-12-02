use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, parse_form, CurrentUser};
use crate::forms::CommentForm;
use crate::models::add_comment_with_audit;

pub async fn post(req: Request) -> Response {
    let Some(user) = CurrentUser::from_request(&req) else {
        return redirect("/login");
    };
    let db = db_from_req(&req);
    let form = match parse_form::<CommentForm>(req).await {
        Ok(f) => f,
        Err(e) => {
            let enc = e.replace(' ', "+");
            return redirect(&format!("/app/board?error={enc}"));
        }
    };

    match add_comment_with_audit(db.as_ref(), form.ticket_id, &user.name, &form.body) {
        Ok(()) => redirect(&format!("/app/tickets/{}?commented=1", form.ticket_id)),
        Err(e) => {
            let enc = e.replace(' ', "+");
            redirect(&format!("/app/tickets/{}?error={enc}", form.ticket_id))
        }
    }
}
