use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::clear_user_session;

pub async fn post(req: Request) -> Response {
    clear_user_session(&req);
    redirect("/")
}
