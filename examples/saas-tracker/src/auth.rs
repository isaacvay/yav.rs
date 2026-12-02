use axum::{
    extract::Request,
    response::{IntoResponse, Response},
};
use std::sync::Arc;
use yav::prelude::*;

use crate::models::{load_workspace_snapshot, AuditEntry, SaasProject, SaasUser, Ticket};

/// Authenticated session user extracted from Yav encrypted session cookies.
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub email: String,
    pub name: String,
    pub role: String,
    pub plan: String,
}

impl CurrentUser {
    pub fn from_request(req: &Request) -> Option<Self> {
        let sess = req.extensions().get::<Session>()?;
        let email = sess.get("user_email")?;
        Some(Self {
            email,
            name: sess
                .get("user_name")
                .unwrap_or_else(|| "Member".to_string()),
            role: sess
                .get("user_role")
                .unwrap_or_else(|| "member".to_string()),
            plan: sess.get("user_plan").unwrap_or_else(|| "Pro".to_string()),
        })
    }

    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

/// Loaded authenticated workspace context passed cleanly into Yav route handlers.
pub struct WorkspaceCtx {
    pub user: CurrentUser,
    pub db: Arc<SqliteDatabaseAdapter>,
    pub csrf: String,
    pub project: SaasProject,
    pub tickets: Vec<Ticket>,
    pub logs: Vec<AuditEntry>,
}

impl WorkspaceCtx {
    #[allow(clippy::result_large_err)]
    pub fn from_request(req: &Request) -> Result<Self, Response> {
        let Some(user) = CurrentUser::from_request(req) else {
            return Err(redirect("/login"));
        };
        let db = db_from_req(req);
        let csrf = csrf_from_req(req);
        let Ok((project, tickets, logs)) = load_workspace_snapshot(db.as_ref()) else {
            return Err(html_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Database load failure",
            ));
        };
        Ok(Self {
            user,
            db,
            csrf,
            project,
            tickets,
            logs,
        })
    }
}

pub fn page_html(node: Node, title: impl Into<String>, status: StatusCode) -> Response {
    let mut resp = yav::server::HtmlPage::new(node)
        .title(title)
        .favicon("/public/favicon.svg")
        .into_response();
    *resp.status_mut() = status;
    resp
}

pub fn db_from_req(req: &Request) -> Arc<SqliteDatabaseAdapter> {
    req.extensions()
        .get::<Arc<SqliteDatabaseAdapter>>()
        .cloned()
        .expect("SqliteDatabaseAdapter extension must be attached to YavApp via .state(db)")
}

pub async fn parse_form<T: yav::server::FromFormData>(req: Request) -> Result<T, String> {
    let form = <yav::server::FormData as axum::extract::FromRequest<()>>::from_request(req, &())
        .await
        .map_err(|(_, msg)| msg.to_string())?;
    form.parse_validated::<T>().map_err(|errs| {
        errs.all()
            .iter()
            .next()
            .and_then(|(f, msgs)| msgs.first().map(|m| format!("{f}: {m}")))
            .unwrap_or_else(|| "Invalid form submission".to_string())
    })
}

pub fn authenticate_credentials(
    db: &dyn DatabaseAdapter,
    email: &str,
    password: &str,
) -> Result<Option<SaasUser>, String> {
    let clean = email.trim().to_ascii_lowercase();
    let users = SaasUser::select()
        .where_param("email", &clean)
        .fetch_all(db)?;
    if let Some(u) = users.into_iter().next() {
        if PasswordHasher::verify_password(password, &u.password_hash) {
            return Ok(Some(u));
        }
    }
    Ok(None)
}

pub fn set_user_session(req: &Request, user: &SaasUser) {
    if let Some(sess) = req.extensions().get::<Session>() {
        sess.set("user_email", &user.email);
        sess.set("user_name", &user.name);
        sess.set("user_role", &user.role);
        sess.set("user_plan", &user.plan);
    }
}

pub fn clear_user_session(req: &Request) {
    if let Some(sess) = req.extensions().get::<Session>() {
        sess.clear();
    }
}

pub fn csrf_from_req(req: &Request) -> String {
    if let Some(tok) = req.extensions().get::<CsrfToken>() {
        return tok.as_str().to_string();
    }
    if let Some(session) = req.extensions().get::<Session>() {
        if let Some(secret) = req.extensions().get::<yav::server::SessionSecret>() {
            return CsrfToken::from_session_with_secret(session, secret.as_bytes())
                .as_str()
                .to_string();
        }
        return CsrfToken::from_session(session).as_str().to_string();
    }
    String::new()
}

pub fn query_param(req: &Request, key: &str) -> Option<String> {
    let query = req.uri().query()?;
    yav::router::parse_query_string(query).remove(key)
}

pub fn flash_from_req(req: &Request) -> Option<(bool, String)> {
    if let Some(err) = query_param(req, "error").filter(|s| !s.trim().is_empty()) {
        return Some((true, err));
    }
    if query_param(req, "saved").as_deref() == Some("1") {
        return Some((false, "Workspace settings saved to SQLite.".to_string()));
    }
    if query_param(req, "created").as_deref() == Some("1") {
        return Some((false, "Issue created and logged atomically.".to_string()));
    }
    if query_param(req, "deleted").as_deref() == Some("1") {
        return Some((false, "Issue deleted and audit entry recorded.".to_string()));
    }
    if query_param(req, "commented").as_deref() == Some("1") {
        return Some((false, "Comment posted to issue timeline.".to_string()));
    }
    None
}
