//! Full-Stack Yav.rs SaaS Issue Tracker Showcase
//!
//! Scaffolded with `yav new saas-tracker` and structured idiomatically with:
//! - File-based routing discovered by `yav::auto_routes!(app)` under `src/routes/`
//! - Declarative `rsx!` views and `#[component]` layouts (`AppLayout`, `WorkspaceLayout`, `TicketQuickCard`)
//! - Strict `0 B` client JS on the public landing page (`/`)
//! - SQLite `#[derive(Model)]` + `#[transactional]` persistence across 5 tables
//! - PasswordHasher auth, encrypted `Session` cookies, HMAC `CsrfToken`, CSV/PDF exports, `Spreadsheet`, and GraphQL SSE

pub mod auth;
pub mod components;
pub mod forms;
pub mod layouts;
pub mod models;
pub mod routes;

use std::sync::Arc;
use yav::prelude::*;

pub fn build_app(db: Arc<SqliteDatabaseAdapter>, csrf_enabled: bool) -> YavApp {
    let csrf = if csrf_enabled {
        CsrfConfig::default().exempt("/graphql")
    } else {
        CsrfConfig::disabled()
    };

    let mut app = YavApp::new()
        .static_dir("public")
        .csrf_protection(csrf)
        .state(db);
    if let Some(port) = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
    {
        app = app.port(port);
    }
    yav::auto_routes!(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{create_ticket_with_audit, init_schema, SaasProject, Ticket};

    #[tokio::test]
    async fn test_saas_tracker_yav_auto_routes_full_stack_e2e() {
        let db = Arc::new(
            SqliteDatabaseAdapter::connect("sqlite::memory:").expect("connect sqlite memory"),
        );
        init_schema(db.as_ref()).expect("schema init");
        assert_eq!(Ticket::count(db.as_ref()).unwrap(), 5);

        // Verify transactional rollback leaves ticket count intact
        let rb = create_ticket_with_audit(
            db.as_ref(),
            "Isaac Yav",
            "Should rollback",
            "desc",
            "High",
            "todo",
            "z",
            "Isaac Yav",
            3,
            true,
        );
        assert!(rb.is_err());
        assert_eq!(Ticket::count(db.as_ref()).unwrap(), 5);

        let client = TestClient::from_app(build_app(Arc::clone(&db), false));

        // 1. Public landing & architecture (.yav SFC) via auto_routes! emit strictly 0 B client JS
        let landing = client.get("/").await;
        assert_eq!(landing.status, StatusCode::OK);
        assert!(landing.body.contains("Yav Cloud Core"));
        assert!(!landing.body.contains("<script"));

        let about = client.get("/about").await;
        assert_eq!(about.status, StatusCode::OK);
        assert!(about.body.contains("Single-binary Rust SSR"));
        assert!(!about.body.contains("<script"));

        // 2. Private workspace routes redirect anonymous users to /login
        let anon_app = client.get("/app").await;
        assert!(anon_app.status.is_redirection());

        // 3. Sign in with seeded admin account
        let login = client
            .post_form(
                "/login",
                &[("email", "demo@yav.rs"), ("password", "yav-saas-2026")],
            )
            .await;
        assert!(login.status.is_redirection());

        // 4. Overview renders charts, KPIs, QuotaBar, ActivityFeed, NotificationCenter, DevTools
        let overview = client.get("/app").await;
        assert_eq!(overview.status, StatusCode::OK);
        assert!(overview.body.contains("Workspace Overview"));
        assert!(overview.body.contains("yav-quota-bar"));
        assert!(overview.body.contains("yav-activity-feed"));
        assert!(overview.body.contains("yav-notification-center"));

        // 5. Kanban board & transactional ticket creation + drag-drop move
        let board = client.get("/app/board").await;
        assert_eq!(board.status, StatusCode::OK);
        assert!(board.body.contains("yav-kanban"));
        assert!(board.body.contains("id=\"yav-signals-runtime\""));

        let created = client
            .post_form(
                "/app/tickets",
                &[
                    ("title", "Deploy multi-page Yav.rs binary"),
                    ("priority", "Urgent"),
                    ("estimate_hours", "7"),
                ],
            )
            .await;
        assert!(created.status.is_redirection());
        assert_eq!(Ticket::count(db.as_ref()).unwrap(), 6);

        let moved = client
            .post_json(
                "/app/board_move",
                &serde_json::json!({ "cardId": "6", "columnId": "done", "rank": "z1" }),
            )
            .await;
        assert_eq!(moved.status, StatusCode::OK);
        assert_eq!(
            Ticket::find_by_id(db.as_ref(), 6)
                .unwrap()
                .unwrap()
                .column_id,
            "done"
        );

        // 6. Dynamic route /app/tickets/:id + comment persistence
        let comment = client
            .post_form(
                "/app/tickets/comment",
                &[("ticket_id", "6"), ("body", "Shipped with auto_routes!")],
            )
            .await;
        assert!(comment.status.is_redirection());
        let detail = client.get("/app/tickets/6").await;
        assert_eq!(detail.status, StatusCode::OK);
        assert!(detail.body.contains("Shipped with auto_routes!"));

        // 7. DataGrid + TreeView + SplitButton + CSV & PDF exports
        let issues = client.get("/app/issues").await;
        assert_eq!(issues.status, StatusCode::OK);
        assert!(issues.body.contains("yav-tree-view"));
        assert!(issues.body.contains("yav-split-button"));

        let csv = client.get("/app/issues_csv").await;
        assert_eq!(csv.status, StatusCode::OK);
        assert!(csv.body.contains("Deploy multi-page Yav.rs binary"));

        let pdf = client.get("/app/issues_pdf").await;
        assert_eq!(pdf.status, StatusCode::OK);
        assert!(pdf.body.starts_with("%PDF-1.4"));

        // 8. Budget Spreadsheet + Billing PricingTable + Settings SQLite persistence
        let budget = client.get("/app/budget").await;
        assert_eq!(budget.status, StatusCode::OK);
        assert!(budget.body.contains("yav-spreadsheet"));
        assert!(budget.body.contains("recalcSheet"));

        let billing = client.get("/app/billing").await;
        assert_eq!(billing.status, StatusCode::OK);
        assert!(billing.body.contains("yav-pricing-table"));

        let settings_post = client
            .post_form(
                "/app/settings",
                &[
                    ("name", "Yav Enterprise"),
                    ("accent_color", "#10b981"),
                    ("tags", "rust, ssr, enterprise"),
                    ("monthly_budget_usd", "25000"),
                ],
            )
            .await;
        assert!(settings_post.status.is_redirection());
        let project = SaasProject::find_by_id(db.as_ref(), 1).unwrap().unwrap();
        assert_eq!(project.name, "Yav Enterprise");
        assert_eq!(project.monthly_budget_usd, 25_000);

        // 9. GraphQL query reading SQLite live + Health endpoint
        let gql = client
            .post_json(
                "/graphql",
                &serde_json::json!({ "query": "{ tickets stats }" }),
            )
            .await;
        assert_eq!(gql.status, StatusCode::OK);
        assert!(gql.body.contains("Deploy multi-page Yav.rs binary"));
        assert!(gql.body.contains(r#""tickets":6"#));

        let health = client.get("/health").await;
        assert_eq!(health.status, StatusCode::OK);
        assert!(health.body.contains(r#""tickets":6"#));
    }

    fn extract_csrf_from_html(html: &str) -> String {
        let marker = r#"name="_csrf" value=""#;
        let idx = html
            .find(marker)
            .expect("expected hidden _csrf input in HTML form");
        let after = &html[idx + marker.len()..];
        let end = after.find('"').expect("closing quote for _csrf value");
        after[..end].to_string()
    }

    #[tokio::test]
    async fn test_saas_tracker_csrf_enabled_end_to_end() {
        let db = Arc::new(
            SqliteDatabaseAdapter::connect("sqlite::memory:").expect("connect sqlite memory"),
        );
        init_schema(db.as_ref()).expect("schema init");
        let client = TestClient::from_app(build_app(Arc::clone(&db), true));

        // Submitting POST without session/token is rejected with 403
        let blocked = client
            .post_form(
                "/login",
                &[("email", "demo@yav.rs"), ("password", "yav-saas-2026")],
            )
            .await;
        assert_eq!(blocked.status, StatusCode::FORBIDDEN);

        // GET /login binds a real CSRF token to session cookie + hidden input
        let login_page = client.get("/login").await;
        assert_eq!(login_page.status, StatusCode::OK);
        let csrf = extract_csrf_from_html(&login_page.body);
        assert!(
            !csrf.is_empty(),
            "GET /login must embed a non-empty session-bound _csrf token"
        );

        let login_ok = client
            .post_form(
                "/login",
                &[
                    ("_csrf", csrf.as_str()),
                    ("email", "demo@yav.rs"),
                    ("password", "yav-saas-2026"),
                ],
            )
            .await;
        assert!(login_ok.status.is_redirection());

        // GET /app/board embeds meta[name="csrf-token"] & _csrf for forms + Kanban drag-drop
        let board = client.get("/app/board").await;
        assert_eq!(board.status, StatusCode::OK);
        assert!(board.body.contains(r#"<meta name="csrf-token""#));
        let board_csrf = extract_csrf_from_html(&board.body);
        assert!(!board_csrf.is_empty());

        let created = client
            .post_form(
                "/app/tickets",
                &[
                    ("_csrf", board_csrf.as_str()),
                    ("title", "CSRF-verified Kanban issue"),
                    ("priority", "High"),
                    ("estimate_hours", "5"),
                ],
            )
            .await;
        assert!(created.status.is_redirection());

        // GraphQL JSON API remains accessible when exempt
        let gql = client
            .post_json("/graphql", &serde_json::json!({ "query": "{ stats }" }))
            .await;
        assert_eq!(gql.status, StatusCode::OK);
    }
}
