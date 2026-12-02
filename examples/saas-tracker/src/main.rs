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

    println!();
    println!("  \x1b[1;36mSaaS Tracker\x1b[0m initialized (DB: {db_url}, {count} tickets)");
    println!("  Demo admin: demo@yav.rs / yav-saas-2026");
    println!();
    println!("  ➜  \x1b[1;32mhttp://{}:{}\x1b[0m", app.host, app.port);
    println!();
    app.serve().await.unwrap();
}
