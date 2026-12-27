use super::*;
use crate::handler::html_response;
use axum::http::StatusCode;
use tower::ServiceExt;

#[test]
fn test_safe_static_output_dir_normal_routes() {
    let root = PathBuf::from("dist");
    assert_eq!(
        safe_static_output_dir(&root, "/about"),
        Some(root.join("about"))
    );
    assert_eq!(
        safe_static_output_dir(&root, "/docs/getting-started"),
        Some(root.join("docs").join("getting-started"))
    );
    assert_eq!(safe_static_output_dir(&root, "/"), Some(root.clone()));
}

#[test]
fn test_safe_static_output_dir_rejects_traversal() {
    let root = PathBuf::from("dist");
    for attack in [
        "/../outside",
        "/docs/../../etc/passwd",
        "/%2e%2e/outside",
        "/%2e%2e%2foutside",
        "/..\\outside",
        "/C:Windows/System32",
        "/foo\\..\\..\\bar",
    ] {
        assert!(
            safe_static_output_dir(&root, attack).is_none(),
            "traversal payload was accepted: {attack}"
        );
    }
}

#[test]
fn test_safe_static_output_dir_rejects_invalid_windows_names() {
    let root = PathBuf::from("dist");
    for bad in ["/con", "/NUL", "/aux", "/%00", "/bad%ZZ", "/%2e%2e"] {
        assert!(
            safe_static_output_dir(&root, bad).is_none(),
            "invalid component was accepted: {bad}"
        );
    }
    // Invalid filename characters are neutralised, trailing dots trimmed.
    assert_eq!(
        safe_static_output_dir(&root, "/file?"),
        Some(root.join("file_"))
    );
    assert_eq!(
        safe_static_output_dir(&root, "/hello.world."),
        Some(root.join("hello.world"))
    );
}

#[test]
fn test_yav_app_builder_defaults() {
    let app = YavApp::new();
    assert_eq!(app.port, 3000);
    assert_eq!(app.host, "127.0.0.1");
    assert!(app.static_dir.is_none());
    assert!(app.routes.is_empty());
}

#[test]
fn test_yav_app_builder_custom() {
    let app = YavApp::new()
        .port(8080)
        .host("0.0.0.0")
        .static_dir("public_assets");

    assert_eq!(app.port, 8080);
    assert_eq!(app.host, "0.0.0.0");
    assert_eq!(app.static_dir, Some(PathBuf::from("public_assets")));
}

#[test]
fn test_app_route_registration() {
    let app = YavApp::new()
        .get("/", |_req| async { html_response(StatusCode::OK, "Home") })
        .post("/submit", |_req| async {
            html_response(StatusCode::CREATED, "Done")
        })
        .put("/update", |_req| async {
            html_response(StatusCode::OK, "Updated")
        })
        .delete("/item", |_req| async {
            html_response(StatusCode::NO_CONTENT, "")
        })
        .patch("/patch", |_req| async {
            html_response(StatusCode::OK, "Patched")
        });

    assert_eq!(app.routes.len(), 5);
    assert_eq!(app.routes[0].path, "/");
    assert_eq!(app.routes[0].method, Method::GET);
    assert_eq!(app.routes[1].path, "/submit");
    assert_eq!(app.routes[1].method, Method::POST);
}

#[test]
fn test_into_router_creates_router() {
    let app = YavApp::new()
        .static_dir("public")
        .get("/", |_req| async { html_response(StatusCode::OK, "Index") })
        .post("/items", |_req| async {
            html_response(StatusCode::CREATED, "Created")
        });

    // into_router must successfully build the router without panicking
    let _router = app.into_router();
}

#[test]
fn test_multiple_methods_on_same_path() {
    let app = YavApp::new()
        .get("/users", |_req| async {
            html_response(StatusCode::OK, "List")
        })
        .post("/users", |_req| async {
            html_response(StatusCode::CREATED, "Create")
        });

    // Must successfully merge multiple methods for the same path
    let _router = app.into_router();
}

#[tokio::test]
async fn test_boxed_handler_execution() {
    let handler =
        BoxedHandler::new(|_req| async { html_response(StatusCode::OK, "hello from handler") });

    let req = Request::builder()
        .uri("/test")
        .body(axum::body::Body::empty())
        .expect("build request");

    let response = handler.call(req).await;
    assert_eq!(response.status(), StatusCode::OK);

    let body_bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    assert_eq!(body_bytes.as_ref(), b"hello from handler");
}

#[tokio::test]
async fn test_boxed_handler_from_zero_arg() {
    let handler =
        BoxedHandler::from_zero_arg(|| async { html_response(StatusCode::ACCEPTED, "zero args") });

    let req = Request::builder()
        .uri("/zero")
        .body(axum::body::Body::empty())
        .expect("build request");

    let response = handler.call(req).await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
}

#[test]
fn test_route_normalization_colon_to_curly() {
    let route = AppRoute::new("/users/:id/posts/*slug", Method::GET, |_req| async {
        html_response(StatusCode::OK, "ok")
    });
    assert_eq!(route.path, "/users/{id}/posts/{*slug}");
}

#[tokio::test]
async fn test_built_in_healthz_routes() {
    use tower::ServiceExt;
    let app = YavApp::new();
    let router = app.into_router();

    let req = Request::builder()
        .uri("/health")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let req_z = Request::builder()
        .uri("/healthz")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_z = router.clone().oneshot(req_z).await.unwrap();
    assert_eq!(resp_z.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_rate_limiter_middleware_in_app() {
    use tower::ServiceExt;
    let config = crate::rate_limit::RateLimitConfig::new()
        .limit_per_window(1)
        .window_duration(std::time::Duration::from_secs(60));

    let app = YavApp::new().rate_limit(config).get("/test", |_req| async {
        html_response(StatusCode::OK, "allowed")
    });

    let router = app.into_router();

    // 1st request -> 200 OK
    let req1 = Request::builder()
        .uri("/test")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp1 = router.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);

    // 2nd request -> 429 Too Many Requests
    let req2 = Request::builder()
        .uri("/test")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp2 = router.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn test_built_in_metrics_endpoint() {
    use tower::ServiceExt;
    let app = YavApp::new().get("/ping", |_req| async {
        html_response(StatusCode::OK, "pong")
    });
    let router = app.into_router();

    // Call /ping
    let req_ping = Request::builder()
        .uri("/ping")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_ping = router.clone().oneshot(req_ping).await.unwrap();
    assert_eq!(resp_ping.status(), StatusCode::OK);

    // Call /metrics
    let req_metrics = Request::builder()
        .uri("/metrics")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_metrics = router.oneshot(req_metrics).await.unwrap();
    assert_eq!(resp_metrics.status(), StatusCode::OK);

    let body_bytes = axum::body::to_bytes(resp_metrics.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(json["total_requests"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn test_app_state_and_extension() {
    use tower::ServiceExt;

    #[derive(Clone)]
    struct DbConfig {
        connection_string: String,
    }

    let app = YavApp::new()
        .state(DbConfig {
            connection_string: "postgres://localhost/test".into(),
        })
        .get("/db", |req: Request| async move {
            let db = req
                .extensions()
                .get::<DbConfig>()
                .expect("DbConfig must be in extensions");
            html_response(StatusCode::OK, db.connection_string.clone())
        });

    let router = app.into_router();
    let req = Request::builder()
        .uri("/db")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = router.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"postgres://localhost/test");
}

#[test]
fn test_app_route_groups() {
    let app = YavApp::new()
        .get("/", |_req| async { html_response(StatusCode::OK, "Home") })
        .group("/api/v1", |api| {
            api.get("/users", |_req| async {
                html_response(StatusCode::OK, "Users")
            })
            .post("/users", |_req| async {
                html_response(StatusCode::CREATED, "Create User")
            })
        })
        .group("admin", |admin| {
            admin.get("/", |_req| async {
                html_response(StatusCode::OK, "Admin Dashboard")
            })
        });

    let paths: Vec<&str> = app.routes.iter().map(|r| r.path.as_str()).collect();
    assert!(paths.contains(&"/"));
    assert!(paths.contains(&"/api/v1/users"));
    assert!(paths.contains(&"/admin"));
}

#[tokio::test]
async fn test_app_openapi_helper() {
    let spec = crate::openapi::OpenApiSpec::new("Test API", "1.0.0").endpoint(
        "/items",
        "GET",
        "List items",
        "items",
    );

    let app = YavApp::new().openapi("/docs", spec);
    let router = app.into_router();

    // 1. Check openapi.json
    let req_json = Request::builder()
        .uri("/docs/openapi.json")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_json = router.clone().oneshot(req_json).await.unwrap();
    assert_eq!(resp_json.status(), StatusCode::OK);
    let body_json = axum::body::to_bytes(resp_json.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(std::str::from_utf8(&body_json)
        .unwrap()
        .contains("Test API"));

    // 2. Check Scalar viewer
    let req_scalar = Request::builder()
        .uri("/docs")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_scalar = router.clone().oneshot(req_scalar).await.unwrap();
    assert_eq!(resp_scalar.status(), StatusCode::OK);

    // 3. Check Swagger viewer
    let req_swagger = Request::builder()
        .uri("/docs/swagger")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_swagger = router.oneshot(req_swagger).await.unwrap();
    assert_eq!(resp_swagger.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_app_i18n_integration() {
    let i18n = yav_core::I18n::new("en")
        .supported_locales(["en", "es"])
        .add_translation("en", "hello", "Hello!")
        .add_translation("es", "hello", "¡Hola!");

    let app = YavApp::new()
        .i18n(i18n)
        .get("/greeting", |req: Request| async move {
            let ctx = crate::action::RouteContext::from_request(&req);
            html_response(StatusCode::OK, ctx.t("hello"))
        });

    let router = app.into_router();

    let req_es = Request::builder()
        .uri("/greeting")
        .header("accept-language", "es-ES,es;q=0.9")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_es = router.oneshot(req_es).await.unwrap();
    assert_eq!(resp_es.status(), StatusCode::OK);
    let body_es = axum::body::to_bytes(resp_es.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(std::str::from_utf8(&body_es).unwrap(), "¡Hola!");
}

#[tokio::test]
async fn test_app_session_auto_commit_and_route_context() {
    let app = YavApp::new()
        .csrf_protection(crate::middleware::CsrfConfig::disabled())
        .session(crate::session::SessionConfig::new().cookie_name("_my_sid"))
        .session_secret(b"yav_app_test_secret_32_bytes_long!".to_vec())
        .post("/api/login", |req: Request| async move {
            let ctx = crate::action::RouteContext::from_request(&req);
            let session = ctx.session().expect("session must be initialized");
            session.set("user", "charlie");
            html_response(StatusCode::OK, "logged in")
        })
        .get("/api/me", |req: Request| async move {
            let ctx = crate::action::RouteContext::from_request(&req);
            let username = ctx
                .session()
                .and_then(|s| s.get("user"))
                .unwrap_or_else(|| "guest".to_string());
            html_response(StatusCode::OK, username)
        });

    let router = app.into_router();

    // 1. Post to login
    let req1 = Request::builder()
        .method("POST")
        .uri("/api/login")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp1 = router.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);

    let set_cookie = resp1
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .expect("Session must auto-commit Set-Cookie header");
    let cookie_str = set_cookie.to_str().unwrap();
    assert!(cookie_str.starts_with("_my_sid="));

    // 2. Query /api/me with cookie
    let cookie_val = cookie_str.split(';').next().unwrap();
    let req2 = Request::builder()
        .uri("/api/me")
        .header(axum::http::header::COOKIE, cookie_val)
        .body(axum::body::Body::empty())
        .unwrap();
    let resp2 = router.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = axum::body::to_bytes(resp2.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(std::str::from_utf8(&body2).unwrap(), "charlie");
}

#[tokio::test]
async fn test_app_custom_middleware_and_not_found_handler() {
    let app = YavApp::new()
        .middleware(
            |req: axum::extract::Request, next: axum::middleware::Next| async move {
                let mut resp = next.run(req).await;
                resp.headers_mut().insert(
                    axum::http::HeaderName::from_static("x-custom-mw"),
                    axum::http::HeaderValue::from_static("applied"),
                );
                resp
            },
        )
        .not_found_handler(|_req| async {
            html_response(StatusCode::NOT_FOUND, "<h1>Custom 404</h1>")
        })
        .get("/ok", |_req| async {
            html_response(StatusCode::OK, "all good")
        });

    let router = app.into_router();

    // Check normal route has custom middleware
    let req1 = Request::builder()
        .uri("/ok")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp1 = router.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(
        resp1
            .headers()
            .get("x-custom-mw")
            .unwrap()
            .to_str()
            .unwrap(),
        "applied"
    );

    // Check 404 route uses custom not_found_handler and has middleware
    let req2 = Request::builder()
        .uri("/does-not-exist")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp2 = router.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        resp2
            .headers()
            .get("x-custom-mw")
            .unwrap()
            .to_str()
            .unwrap(),
        "applied"
    );
    let body2 = axum::body::to_bytes(resp2.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(std::str::from_utf8(&body2).unwrap(), "<h1>Custom 404</h1>");
}

#[tokio::test]
async fn test_http_method_override_and_ctx_handlers() {
    let app = YavApp::new()
        .csrf_protection(crate::middleware::CsrfConfig::disabled())
        .get("/zero", || async {
            html_response(StatusCode::OK, "zero-arg")
        })
        .get_ctx("/users/:id", |ctx| async move {
            let id = ctx.param("id").unwrap_or("0");
            html_response(StatusCode::OK, format!("user:{id}"))
        })
        .delete_ctx("/items/:id", |ctx| async move {
            let id = ctx.param("id").unwrap_or("0");
            html_response(StatusCode::OK, format!("deleted:{id}"))
        })
        .put_ctx("/items/:id", |ctx| async move {
            let id = ctx.param("id").unwrap_or("0");
            html_response(StatusCode::OK, format!("updated:{id}"))
        });

    let router = app.into_router();

    // 1. Zero-arg handler
    let req_zero = Request::builder()
        .uri("/zero")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_zero = router.clone().oneshot(req_zero).await.unwrap();
    assert_eq!(resp_zero.status(), StatusCode::OK);

    // 2. Context handler
    let req_ctx = Request::builder()
        .uri("/users/42")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_ctx = router.clone().oneshot(req_ctx).await.unwrap();
    let body_ctx = axum::body::to_bytes(resp_ctx.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body_ctx[..], b"user:42");

    // 3. Form POST with _method=DELETE
    let req_del = Request::builder()
        .method("POST")
        .uri("/items/99")
        .header(
            axum::http::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(axum::body::Body::from("_method=DELETE&confirm=yes"))
        .unwrap();
    let resp_del = router.clone().oneshot(req_del).await.unwrap();
    assert_eq!(resp_del.status(), StatusCode::OK);
    let body_del = axum::body::to_bytes(resp_del.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body_del[..], b"deleted:99");

    // 4. POST with X-HTTP-Method-Override: PUT
    let req_put = Request::builder()
        .method("POST")
        .uri("/items/77")
        .header("x-http-method-override", "PUT")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp_put = router.oneshot(req_put).await.unwrap();
    assert_eq!(resp_put.status(), StatusCode::OK);
    let body_put = axum::body::to_bytes(resp_put.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body_put[..], b"updated:77");
}

#[tokio::test]
async fn test_dispatch_in_process_and_error_boundary() {
    let app = YavApp::new()
        .get("/hello", || async {
            html_response(StatusCode::OK, "<h1>Hello in-process</h1>")
        })
        .route(
            "/boom",
            Method::GET,
            BoxedHandler::from_zero_arg(|| async {
                html_response(StatusCode::INTERNAL_SERVER_ERROR, "raw panic")
            })
            .with_error_boundary(|status| {
                html_response(status, format!("Handled error: {}", status.as_u16()))
            }),
        );

    let router = app.into_router();
    let ok = dispatch_router(&router, Method::GET, "/hello", &[], Vec::new())
        .await
        .unwrap();
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(
        std::str::from_utf8(&ok.body).unwrap(),
        "<h1>Hello in-process</h1>"
    );

    let boom = dispatch_router(&router, Method::GET, "/boom", &[], Vec::new())
        .await
        .unwrap();
    assert_eq!(boom.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        std::str::from_utf8(&boom.body).unwrap(),
        "Handled error: 500"
    );
}

#[tokio::test]
async fn test_with_streaming_loading_emits_shell_and_resolved_chunk() {
    let handler = BoxedHandler::from_zero_arg(|| async {
        html_response(StatusCode::OK, "<main>Loaded Data</main>")
    })
    .with_streaming_loading(|| {
        yav_core::Node::Element(
            yav_core::Element::new("div").child(yav_core::Node::text("Loading skeleton...")),
        )
    });

    let req = Request::builder()
        .method(Method::GET)
        .uri("/slow")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = handler.call(req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = std::str::from_utf8(&bytes).unwrap();
    assert!(body.contains("Loading skeleton..."));
    assert!(body.contains("<main>Loaded Data</main>"));
    assert!(body.contains("yav-loading-root"));
}

#[tokio::test]
async fn test_export_static_with_csrf_dynamic_paths_custom_seo_and_skip_non_html() {
    #[derive(Clone)]
    struct SiteTitle(String);

    let dir = std::env::temp_dir().join(format!("yav_ssg_adv_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let app = YavApp::new()
        .state(SiteTitle("Yav Native SEO".to_string()))
        .seo(
            crate::seo::SiteSeo::new("https://yav.rs")
                .site_name("Yav Studio")
                .title_template("%s | Yav Studio")
                .default_description("Fast Rust SSR & SSG"),
        )
        .get("/", || async {
            let st = yav_core::use_state::<SiteTitle>().unwrap();
            crate::handler::HtmlPage::new(yav_core::Node::Element(
                yav_core::Element::new("h1").child(yav_core::Node::text(st.0)),
            ))
            .title("Home")
        })
        .get_with("/dashboard", |csrf: crate::forms::CsrfToken| async move {
            crate::handler::HtmlPage::new(yav_core::Node::text(csrf.as_str()))
                .title("Dashboard")
                .noindex()
        })
        .get("/blog/:slug", |req: Request| async move {
            let ctx = crate::action::RouteContext::from_request(&req);
            let slug = ctx.param("slug").unwrap_or("unknown").to_string();
            crate::handler::HtmlPage::new(yav_core::Node::text(format!("Post: {slug}")))
                .title(format!("Post {slug}"))
        })
        .static_paths("/blog/:slug", || async {
            vec![static_param("slug", "rust-ssg")]
        })
        .get("/redirect-me", || async { crate::handler::redirect("/") })
        .get("/api/raw", || async {
            crate::handler::json_response(StatusCode::OK, &serde_json::json!({"ok": true}))
        })
        .get("/sitemap.xml", || async {
            crate::seo::Sitemap::new().add(crate::seo::SitemapEntry::new("https://yav.rs/custom"))
        })
        .get("/robots.txt", || async {
            crate::seo::RobotsTxt::new()
                .user_agent("*", ["/"], ["/dashboard"])
                .sitemap("https://yav.rs/sitemap.xml")
        })
        .not_found_handler(|| async {
            let st = yav_core::use_state::<SiteTitle>().unwrap();
            crate::handler::HtmlPage::new(yav_core::Node::text(format!("404 on {}", st.0)))
                .status(StatusCode::NOT_FOUND)
                .title("Not Found")
        });

    let report = app
        .export_static_with_options(&dir, &ExportOptions::new("https://yav.rs"))
        .await
        .expect("export_static_with_options succeeds");

    assert!(report.exported_routes.contains(&"/".to_string()));
    assert!(report.exported_routes.contains(&"/dashboard".to_string()));
    assert!(report
        .exported_routes
        .contains(&"/blog/rust-ssg".to_string()));
    assert!(!report.exported_routes.contains(&"/redirect-me".to_string()));
    assert!(!report.exported_routes.contains(&"/api/raw".to_string()));
    assert!(report.wrote_404);
    assert!(report.custom_sitemap_written);
    assert!(report.custom_robots_written);

    // Home page has auto-injected canonical, title template, OG tags
    let index_html = std::fs::read_to_string(dir.join("index.html")).unwrap();
    assert!(index_html.contains("<title>Home | Yav Studio</title>"));
    assert!(index_html.contains(r#"<link rel="canonical" href="https://yav.rs/" />"#));
    assert!(index_html.contains(r#"<meta property="og:site_name" content="Yav Studio" />"#));

    // CsrfToken extractor succeeded without 500 error
    let dash_html = std::fs::read_to_string(dir.join("dashboard/index.html")).unwrap();
    assert!(!dash_html.contains("Session middleware missing"));
    assert!(dash_html.contains("noindex"));

    // Dynamic route was rendered with RouteParams
    let blog_html = std::fs::read_to_string(dir.join("blog/rust-ssg/index.html")).unwrap();
    assert!(blog_html.contains("Post: rust-ssg"));

    // Custom sitemap.xml and robots.txt were written as files, NOT directories!
    assert!(dir.join("sitemap.xml").is_file());
    assert!(dir.join("robots.txt").is_file());
    assert!(std::fs::read_to_string(dir.join("sitemap.xml"))
        .unwrap()
        .contains("https://yav.rs/custom"));

    // Redirect and non-HTML JSON endpoint were cleanly skipped
    assert!(!dir.join("redirect-me/index.html").exists());
    assert!(!dir.join("api/raw/index.html").exists());

    // 404 had state injected
    let nf_html = std::fs::read_to_string(dir.join("404.html")).unwrap();
    assert!(nf_html.contains("404 on Yav Native SEO"));

    let _ = std::fs::remove_dir_all(&dir);
}
