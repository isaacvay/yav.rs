//! Integration tests exercising v0.3.x hardening and cross-module wiring end to end.

use yav::prelude::*;
use yav::server::axum::body::Body;
use yav::server::axum::http::{header, Request, StatusCode};
use yav::server::error::YavError;
use yav::server::studio::SlowQueryLog;

#[tokio::test]
async fn studio_protected_enforces_auth_predicate() {
    let app = YavApp::new()
        .slow_query_log(SlowQueryLog::new(16, 10.0))
        .image_disk_cache(std::env::temp_dir().join("yav_test_img_cache_v031"))
        .studio_protected(
            "/_yav/studio",
            "demo-app",
            None,
            SlowQueryLog::new(16, 10.0),
            |headers| async move {
                headers
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    == Some("Bearer studio-secret")
            },
        );
    let client = TestClient::from_app(app);

    let denied = client.get("/_yav/studio").await;
    denied.assert_status(StatusCode::UNAUTHORIZED);

    let allowed = client
        .send(
            Request::builder()
                .uri("/_yav/studio")
                .header(header::AUTHORIZATION, "Bearer studio-secret")
                .body(Body::empty())
                .expect("valid request"),
        )
        .await;
    allowed.assert_status(StatusCode::OK);
    assert!(allowed.body.contains("demo-app"));
}

#[test]
fn form_data_parse_refined_validates_domain_types() {
    let mut map = std::collections::HashMap::new();
    map.insert("email".to_string(), "alice@example.com".to_string());
    map.insert("slug".to_string(), "hello-yav-031".to_string());
    map.insert("pct".to_string(), "bad-number".to_string());
    let form = FormData(map);
    let mut errors = FormErrors::new();

    let email: Option<EmailAddr> = form.parse_refined("email", &mut errors);
    let slug: Option<Slug> = form.parse_refined("slug", &mut errors);
    let pct: Option<Percentage> = form.parse_refined("pct", &mut errors);

    assert!(email.is_some());
    assert!(slug.is_some());
    assert!(pct.is_none());
    assert!(errors.first("pct").is_some());
}

#[test]
fn tracked_signal_and_create_effect_work_via_prelude() {
    use std::sync::{Arc, Mutex};
    let count = TrackedSignal::new(1i32);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let count_cb = count.clone();

    create_effect(move || {
        let v = count_cb.get_tracked();
        seen_cb.lock().unwrap_or_else(|e| e.into_inner()).push(v);
    });

    count.set(2);
    count.set(5);
    assert_eq!(
        *seen.lock().unwrap_or_else(|e| e.into_inner()),
        vec![1, 2, 5]
    );
}

#[tokio::test]
async fn session_try_rotate_id_and_rfc9457_errors_work() {
    let session = Session::new();
    let id1 = session.try_rotate_id().expect("OS CSPRNG should succeed");
    let id2 = session.try_rotate_id().expect("OS CSPRNG should succeed");
    assert_ne!(id1, id2);
    assert_eq!(id1.len(), 32);

    let resp = YavError::BadRequest("invalid input".into())
        .into_negotiated_response(Some("application/json"), Some("req-031"));
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/problem+json; charset=utf-8")
    );
}
