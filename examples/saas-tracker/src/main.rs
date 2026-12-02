use saas_tracker::{
    build_app,
    models::{init_schema, Ticket},
};
use std::sync::Arc;
use yav::prelude::*;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let db_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_string());
    let db = Arc::new(
        SqliteDatabaseAdapter::connect(&db_url).expect("failed to connect to SQLite database"),
    );
    init_schema(db.as_ref()).expect("failed to initialize SQLite schema");

    let count = Ticket::count(db.as_ref()).unwrap_or(0);
    let app = build_app(db, true);

    println!(
        "  ➜  SaaS Tracker: http://{}:{} (DB: {db_url}, {count} tickets)",
        app.host, app.port
    );
    println!("  ➜  Demo admin:   demo@yav.rs / yav-saas-2026");
    app.serve().await.unwrap();
}
