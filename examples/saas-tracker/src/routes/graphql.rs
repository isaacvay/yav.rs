use axum::{extract::Request, response::Response};
use std::sync::Arc;
use yav::prelude::*;

use crate::auth::db_from_req;
use crate::models::Ticket;

fn schema_for(db: Arc<SqliteDatabaseAdapter>) -> Arc<GraphQlSchema> {
    let db_tickets = Arc::clone(&db);
    let db_stats = Arc::clone(&db);
    let query = GraphQlObject::new("Query")
        .field("tickets", GraphQlType::String, move |_args| {
            let rows = Ticket::find_all(db_tickets.as_ref(), Some(100), None)?;
            let list: Vec<serde_json::Value> = rows
                .into_iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "column_id": t.column_id,
                        "priority": t.priority,
                        "assignee": t.assignee,
                        "estimate_hours": t.estimate_hours,
                    })
                })
                .collect();
            Ok(serde_json::Value::Array(list))
        })
        .field("stats", GraphQlType::String, move |_args| {
            let count = Ticket::count(db_stats.as_ref())?;
            Ok(serde_json::json!({ "tickets": count, "engine": "sqlite" }))
        });

    let subs = GraphQlSubscriptions::new().field("updates", GraphQlType::String, move |_args| {
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            let _ = tx
                .send(serde_json::json!({ "status": "connected", "source": "saas-tracker" }))
                .await;
        });
        rx
    });

    Arc::new(GraphQlSchema::new(query).with_subscriptions(subs))
}

pub async fn get(req: Request) -> Response {
    let db = db_from_req(&req);
    graphql_handler(schema_for(db), req).await
}

pub async fn post(req: Request) -> Response {
    let db = db_from_req(&req);
    graphql_handler(schema_for(db), req).await
}
