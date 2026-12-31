use crate::{AppState, config::Config, initialize, router};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool, postgres::PgConnectOptions};
use tower::ServiceExt;
use uuid::Uuid;

fn local_app() -> Router {
    let c = Config::from_lookup(|_| None).unwrap();
    let pool = PgPool::connect_lazy(&c.database_url).unwrap();
    router(AppState::new(pool, c))
}
#[tokio::test]
async fn request_limit_and_privacy_headers() {
    let app = local_app();
    for i in 0..11 {
        let req = Request::post("/api/auth/login")
            .header("content-type", "application/json")
            .header("x-forwarded-for", format!("192.0.2.{i}"))
            .body(Body::from("{}"))
            .unwrap();
        let r = app.clone().oneshot(req).await.unwrap();
        assert_eq!(r.status(), if i < 10 { 422 } else { 429 });
        assert_eq!(r.headers()["cache-control"], "no-store");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff");
        assert_eq!(r.headers()["referrer-policy"], "no-referrer");
        assert!(r.headers().contains_key("x-request-id"));
        if i == 10 {
            assert!(r.headers().contains_key("retry-after"));
        }
    }
}
#[tokio::test]
async fn cors_only_allows_configured_origins() {
    let app = local_app();
    for (origin, method, headers, allowed) in [
        (
            "http://localhost:5173",
            "PUT",
            "Authorization,Content-Type,X-Requested-With,Idempotency-Key",
            true,
        ),
        ("http://localhost:5173", "PUT", "X-Unapproved-Header", false),
        ("http://localhost:5173", "PATCH", "Content-Type", false),
        ("https://example.invalid", "POST", "Content-Type", false),
    ] {
        let req = Request::builder()
            .method("OPTIONS")
            .uri("/api/projects")
            .header("origin", origin)
            .header("access-control-request-method", method)
            .header("access-control-request-headers", headers)
            .body(Body::empty())
            .unwrap();
        let r = app.clone().oneshot(req).await.unwrap();
        assert_eq!(r.status(), if allowed { 200 } else { 400 });
        assert_eq!(
            r.headers().contains_key("access-control-allow-origin"),
            allowed
        );
    }
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    data: Value,
    bearer: &str,
    cookie: &str,
) -> (StatusCode, Value, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if !bearer.is_empty() {
        request = request.header("authorization", format!("Bearer {bearer}"));
    }
    if !cookie.is_empty() {
        request = request
            .header("cookie", cookie)
            .header("x-requested-with", "XMLHttpRequest");
    }
    let res = app
        .clone()
        .oneshot(request.body(Body::from(data.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let cookie = res
        .headers()
        .get("set-cookie")
        .map(|h| h.to_str().unwrap().split(';').next().unwrap().to_string())
        .unwrap_or_default();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let response = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (status, response, cookie)
}
#[tokio::test]
#[ignore = "requires PF_MIGRATION_TEST_URL permitting disposable schema creation"]
async fn postgres_router_concurrency_and_acceptance() {
    let options = std::env::var("PF_MIGRATION_TEST_URL")
        .unwrap()
        .parse::<PgConnectOptions>()
        .unwrap();
    let admin = PgPool::connect_with(options.clone()).await.unwrap();
    let schema = format!("pf_api_{}", Uuid::new_v4().simple());
    sqlx::query(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&admin)
        .await
        .unwrap();
    let pool = PgPool::connect_with(options.options([("search_path", &schema)]))
        .await
        .unwrap();
    let cfg = Config::from_lookup(|_| None).unwrap();
    initialize(&pool, &cfg).await.unwrap();
    let app = router(AppState::new(pool.clone(), cfg));
    let (status, session, cookie) = call(
        &app,
        "POST",
        "/api/teams",
        json!({
            "team_code":"one",
            "team_title":"Первая",
            "leader_login":"leader",
            "password":Uuid::new_v4()
        }),
        "",
        "",
    )
    .await;
    assert_eq!(status, 201);
    let token = session["access_token"].as_str().unwrap();
    for (path, field) in [
        ("/api/projects/invalid", "path.project_id"),
        ("/api/projects?limit=x", "query.limit"),
        ("/api/projects?offset=x", "query.offset"),
    ] {
        let (status, body, _) = call(&app, "GET", path, Value::Null, token, "").await;
        assert_eq!(status, 422);
        assert_eq!(body["field_errors"][0]["field"], field);
    }
    let (status, body, _) = call(
        &app,
        "POST",
        "/api/projects",
        json!({"name":"Import","source":"import","initial_document":{}}),
        token,
        "",
    )
    .await;
    assert_eq!(status, 422);
    assert!(
        body["field_errors"][0]["field"]
            .as_str()
            .unwrap()
            .starts_with("body.initial_document")
    );
    let (status, p, _) = call(
        &app,
        "POST",
        "/api/projects",
        json!({"source":"empty","name":"Проект"}),
        token,
        "",
    )
    .await;
    assert_eq!(status, 201);
    let path = format!("/api/projects/{}", p["id"].as_str().unwrap());
    let update = json!({"name":"Новый","expected_version":1,"schema_version":3,"sheets":p["sheets"],"active_sheet_id":p["active_sheet_id"]});
    let (a, b) = tokio::join!(
        call(&app, "PUT", &path, update.clone(), token, ""),
        call(&app, "PUT", &path, update, token, "")
    );
    let (winner, stale) = if a.0 == 200 { (a, b) } else { (b, a) };
    assert_eq!(winner.0, 200);
    assert_eq!(stale.0, 409);
    assert_eq!(stale.1["meta"]["server_version"], 2);
    let exact = "99999999999999999999.123456789012345678";
    let fact = json!({
        "sheet_key":"shift_1",
        "project_version":1,
        "engine_version":"2.2.0-provisional",
        "schema_version":3,
        "input_hash":"c".repeat(64),
        "input_snapshot":p["sheets"][0],
        "valid_output":exact,
        "raw_output":2,
        "vpp_min":"1.00",
        "bottleneck_node":null,
        "bottleneck_load_pct":null,
        "nzp_qty":exact,
        "nzp_rub":"2.50",
        "total_cost_rub":"3.00",
        "revenue_rub":"6.00",
        "profit_rub":"3.00",
        "unit_cost_rub":"2.00",
        "division_by_zero":false,
        "marks":[],
        "summary":{}
    });
    let (status, r, _) = call(&app, "POST", &format!("{path}/runs"), fact, token, "").await;
    assert_eq!(status, 201);
    assert_eq!(r["valid_output"], exact);
    assert_eq!(r["nzp_rub"], "2.50");
    let (status, check, _) = call(
        &app,
        "POST",
        &format!("{path}/acceptance-check"),
        json!({"run_id":r["id"],"sheet_key":"shift_1"}),
        token,
        "",
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(check["document_version"], 2);
    assert_eq!(
        check["criteria"]["output_deviation"],
        "99999999999999999989.123456789012345678"
    );
    for query in [
        "expected_version",
        "expected_version=",
        "expected_version=abc",
        "expected_version=0",
        "expected_version=-1",
        "expected_version=2.0",
        "expected_version=2147483648",
        "expected_version=2&expected_version=2",
        "expected_version=1&expected%5Fversion=2",
    ] {
        let url = format!("{path}?{query}");
        let (status, error, _) = call(&app, "DELETE", &url, Value::Null, token, "").await;
        assert_eq!(status, 422, "{query}");
        assert_eq!(error["code"], "VALIDATION_ERROR");
        assert_eq!(error["field_errors"][0]["field"], "query.expected_version");
    }
    let old = format!("{path}?expected_version=1");
    let (status, conflict, _) = call(&app, "DELETE", &old, Value::Null, token, "").await;
    assert_eq!(status, 409);
    assert_eq!(conflict["code"], "VERSION_CONFLICT");
    assert_eq!(conflict["meta"], stale.1["meta"]);
    let checks = format!("{path}/acceptance-checks");
    let (status, kept, _) = call(&app, "GET", &checks, Value::Null, token, "").await;
    assert_eq!(status, 200);
    assert_eq!(kept["total"], 1);
    assert_eq!(kept["items"][0]["id"], check["id"]);

    let latest = format!("{path}?expected_version=2");
    assert_eq!(
        call(&app, "DELETE", &latest, Value::Null, token, "")
            .await
            .0,
        204
    );
    assert_eq!(
        call(&app, "GET", &path, Value::Null, token, "").await.0,
        404
    );

    let (status, legacy, _) = call(
        &app,
        "POST",
        "/api/projects",
        json!({"source":"empty","name":"Без проверки версии"}),
        token,
        "",
    )
    .await;
    assert_eq!(status, 201);
    let legacy_path = format!("/api/projects/{}", legacy["id"].as_str().unwrap());
    assert_eq!(
        call(&app, "DELETE", &legacy_path, Value::Null, token, "")
            .await
            .0,
        204
    );
    assert_eq!(
        call(&app, "GET", &legacy_path, Value::Null, token, "")
            .await
            .0,
        404
    );

    let refresh = |c| call(&app, "POST", "/api/auth/refresh", Value::Null, "", c);
    let (a, b) = tokio::join!(refresh(&cookie), refresh(&cookie));
    let (new, reused) = if a.0 == 200 { (a, b) } else { (b, a) };
    assert_eq!(new.0, 200);
    assert_eq!(reused.0, 401);
    assert_eq!(reused.1["code"], "AUTH_REFRESH_REUSED");
    assert_eq!(refresh(&new.2).await.1["code"], "AUTH_REFRESH_REUSED");
    sqlx::query("UPDATE users SET is_active=false")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "GET", &path, Value::Null, token, "").await.0,
        401
    );
    pool.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&admin)
        .await
        .unwrap();
}
#[tokio::test]
async fn static_assets_do_not_shadow_api() {
    let dir = std::env::temp_dir().join(format!("pf-assets-{}", Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("pkg")).unwrap();
    std::fs::create_dir_all(dir.join("api")).unwrap();
    for name in [
        "index.html",
        "sw.js",
        "manifest.webmanifest",
        "pkg/app.wasm",
        "api/unknown",
    ] {
        std::fs::write(dir.join(name), b"fixture").unwrap();
    }
    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.web_dir = Some(dir.to_string_lossy().into_owned());
    let pool = PgPool::connect_lazy(&cfg.database_url).unwrap();
    let app = router(AppState::new(pool, cfg));
    for path in [
        "/",
        "/index.html",
        "/sw.js",
        "/manifest.webmanifest",
        "/pkg/app.wasm",
        "/api/unknown",
    ] {
        let r = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        if path == "/api/unknown" {
            assert_eq!(r.status(), 404);
            assert_eq!(r.headers()["content-type"], "application/json");
            continue;
        }
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["cache-control"], "no-cache");
        if path.ends_with(".wasm") {
            assert_eq!(r.headers()["content-type"], "application/wasm");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn all_documented_routes_are_registered() {
    let app = local_app();
    let (status, schema, _) = call(&app, "GET", "/api/openapi.json", Value::Null, "", "").await;
    assert_eq!(status, 200);
    let mut count = 0;
    for (path, methods) in schema["paths"].as_object().unwrap() {
        let mut url = path.clone();
        for key in ["team_id", "project_id", "invite_id", "run_id", "loss_id"] {
            url = url.replace(&format!("{{{key}}}"), &Uuid::nil().to_string());
        }
        for method in methods.as_object().unwrap().keys() {
            count += 1;
            if matches!(url.as_str(), "/api/health" | "/api/health/ready") {
                continue;
            }
            let (status, _, _) = call(&app, &method.to_uppercase(), &url, json!({}), "", "").await;
            assert!(
                matches!(status.as_u16(), 200 | 204 | 401 | 422),
                "{method} {url} returned {status}"
            );
        }
    }
    assert_eq!(count, 27);
}
