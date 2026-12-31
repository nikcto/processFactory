use crate::{
    AppState,
    auth::{self, CurrentUser},
    error::{ApiError, ApiResult},
    projects,
    repository::{Collection, Page, page},
    runs,
};
use axum::{
    Json, Router,
    extract::{ConnectInfo, FromRequest, FromRequestParts, Query, RawPathParams, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header, request::Parts},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tower_http::cors::CorsLayer;
use uuid::Uuid;

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        auth::current(state, &parts.headers).await
    }
}
struct Path<T>(T);
impl<T: serde::de::DeserializeOwned + Send> FromRequestParts<AppState> for Path<T> {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        if let Ok(axum::extract::Path(value)) =
            axum::extract::Path::<T>::from_request_parts(parts, state).await
        {
            return Ok(Self(value));
        }
        if let Ok(params) = RawPathParams::from_request_parts(parts, state).await {
            for (name, value) in params.iter() {
                if Uuid::parse_str(value).is_err() {
                    return Err(ApiError::validation(
                        &format!("path.{name}"),
                        "Ожидался UUID.",
                    ));
                }
            }
        }
        Err(ApiError::validation("path", "Некорректные параметры пути."))
    }
}
struct Data(Value);
impl FromRequest<AppState> for Data {
    type Rejection = ApiError;
    async fn from_request(req: Request, state: &AppState) -> ApiResult<Self> {
        Json::<Value>::from_request(req, state)
            .await
            .map(|Json(v)| Data(v))
            .map_err(|_| ApiError::validation("body", "Ожидался допустимый документ JSON."))
    }
}
const ALLOWED_HEADERS: &str = "accept, accept-language, content-language, content-type, authorization, x-requested-with, x-bootstrap-token, idempotency-key";
fn preflight_allowed(req: &Request, state: &AppState) -> bool {
    let h = req.headers();
    if req.method() != Method::OPTIONS
        || !h.contains_key(header::ORIGIN)
        || !h.contains_key(header::ACCESS_CONTROL_REQUEST_METHOD)
    {
        return true;
    }
    let origin = h[header::ORIGIN].to_str().unwrap_or_default();
    state
        .config
        .cors_origins
        .iter()
        .any(|v| v == origin && v != "*")
        && matches!(
            h[header::ACCESS_CONTROL_REQUEST_METHOD].to_str(),
            Ok("GET" | "POST" | "PUT" | "DELETE")
        )
        && h.get_all(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .iter()
            .all(|value| {
                value.to_str().is_ok_and(|v| {
                    v.split(',').all(|name| {
                        ALLOWED_HEADERS
                            .split(", ")
                            .any(|allowed| allowed.eq_ignore_ascii_case(name.trim()))
                    })
                })
            })
}
async fn context(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let api = path == "/api" || path.starts_with("/api/");
    let preflight = req.method() == Method::OPTIONS
        && req
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let mut r = if !preflight_allowed(&req, &state) {
        ApiError::new(400, "BAD_REQUEST", "Запрос CORS не разрешён.").into_response()
    } else {
        next.run(req).await
    };
    if preflight && r.status().is_success() {
        r.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(ALLOWED_HEADERS),
        );
    }
    if matches!(r.status().as_u16(), 400 | 413 | 415 | 422)
        && !r
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|h| h == "application/json")
    {
        r = ApiError::validation("request", "Некорректные параметры запроса.").into_response();
    }
    let h = r.headers_mut();
    h.insert("x-request-id", Uuid::new_v4().to_string().parse().unwrap());
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(
        "cache-control",
        HeaderValue::from_static(if api { "no-store" } else { "no-cache" }),
    );
    r
}
async fn limit(State(s): State<AppState>, req: Request, next: Next) -> ApiResult<Response> {
    let namespace = match req.uri().path() {
        "/api/teams" => "bootstrap",
        "/api/auth/refresh" => {
            auth::csrf(req.headers())?;
            "refresh"
        }
        "/api/auth/join" => "join",
        _ => "login",
    };
    let ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|a| a.0.ip().to_string())
        .unwrap_or_else(|| "unknown-client".into());
    s.limiter.check(namespace, &ip, &s.config).await?;
    Ok(next.run(req).await)
}
async fn ready(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    sqlx::query("SELECT 1")
        .execute(&s.pool)
        .await
        .map_err(|_| {
            ApiError::new(
                503,
                "SERVICE_UNAVAILABLE",
                "База данных временно недоступна.",
            )
        })?;
    Ok(Json(json!({"status":"ok","db":"connected"})))
}
fn session(s: &AppState, status: StatusCode, session: auth::Session) -> ApiResult<Response> {
    Ok((
        status,
        [(
            header::SET_COOKIE,
            auth::session_cookie(Some(&session.refresh), &s.config)?,
        )],
        Json(session.body),
    )
        .into_response())
}
async fn bootstrap(State(s): State<AppState>, h: HeaderMap, Data(v): Data) -> ApiResult<Response> {
    session(&s, StatusCode::CREATED, auth::bootstrap(&s, &h, v).await?)
}
async fn join(State(s): State<AppState>, Data(v): Data) -> ApiResult<Response> {
    session(&s, StatusCode::CREATED, auth::join(&s, v).await?)
}
async fn login(State(s): State<AppState>, Data(v): Data) -> ApiResult<Response> {
    session(&s, StatusCode::OK, auth::login(&s, v).await?)
}
async fn refresh(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Response> {
    session(&s, StatusCode::OK, auth::refresh(&s, &h).await?)
}
async fn logout(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Response> {
    auth::logout(&s, &h).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, auth::session_cookie(None, &s.config)?)],
    )
        .into_response())
}
async fn me(State(s): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    let mut conn = s.pool.acquire().await?;
    Ok(Json(auth::profile(&mut conn, u.user_id).await?))
}
async fn revoke(
    State(s): State<AppState>,
    u: CurrentUser,
    Path((team, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    auth::check_team(&u, team)?;
    sqlx::query("UPDATE invites SET revoked_at=now() WHERE team_id=$1 AND id=$2 RETURNING id")
        .bind(team)
        .bind(id)
        .fetch_one(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn invite(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Data(v): Data,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(auth::invite_create(&s, &u, id, v).await?),
    ))
}
async fn list_projects(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    page(&s.pool, &u, Collection::Projects, u.team_id, p)
        .await
        .map(Json)
}
async fn list_invites(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    page(&s.pool, &u, Collection::Invites, id, p)
        .await
        .map(Json)
}
async fn list_runs(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    page(&s.pool, &u, Collection::Runs, id, p).await.map(Json)
}
async fn list_losses(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    page(&s.pool, &u, Collection::Losses, id, p).await.map(Json)
}
async fn list_checks(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    page(&s.pool, &u, Collection::Checks, id, p).await.map(Json)
}
async fn create_project(
    State(s): State<AppState>,
    u: CurrentUser,
    Data(v): Data,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(projects::create(&s.pool, &u, v).await?),
    ))
}
async fn get_project(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    projects::get(&s.pool, &u, id).await.map(Json)
}
async fn update_project(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Data(v): Data,
) -> ApiResult<Json<Value>> {
    projects::update(&s.pool, &u, id, v).await.map(Json)
}
#[derive(serde::Deserialize)]
struct DeleteProjectQuery {
    expected_version: Option<String>,
}
impl DeleteProjectQuery {
    fn version(uri: &Uri) -> ApiResult<Option<i32>> {
        let invalid = || {
            ApiError::validation(
                "query.expected_version",
                "Укажите версию проекта один раз целым числом от 1 до 2147483647.",
            )
        };
        // A malformed or repeated version must never fall back to an unconditional delete.
        let Query(query) = Query::<Self>::try_from_uri(uri).map_err(|_| invalid())?;
        let Some(raw) = query.expected_version else {
            return Ok(None);
        };
        if !raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let version = raw.parse::<i32>().map_err(|_| invalid())?;
        if version == 0 {
            return Err(invalid());
        }
        Ok(Some(version))
    }
}
async fn remove_project(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    uri: Uri,
) -> ApiResult<StatusCode> {
    projects::remove(&s.pool, &u, id, DeleteProjectQuery::version(&uri)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn get_run(
    State(s): State<AppState>,
    u: CurrentUser,
    Path((id, run)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    runs::get(&s.pool, &u, id, run).await.map(Json)
}
async fn update_loss(
    State(s): State<AppState>,
    u: CurrentUser,
    Path((id, loss)): Path<(Uuid, Uuid)>,
    Data(v): Data,
) -> ApiResult<Json<Value>> {
    projects::save_loss(&s.pool, &u, id, Some(loss), v)
        .await
        .map(Json)
}
async fn remove_loss(
    State(s): State<AppState>,
    u: CurrentUser,
    Path((id, loss)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    projects::remove_loss(&s.pool, &u, id, loss).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn create_loss(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Data(v): Data,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(projects::save_loss(&s.pool, &u, id, None, v).await?),
    ))
}
async fn create_run(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Data(v): Data,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(runs::create(&s.pool, &u, id, v).await?),
    ))
}
async fn accept(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<Uuid>,
    Data(v): Data,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(runs::accept(&s.pool, &u, id, v).await?),
    ))
}

pub fn router(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter(|v| *v != "*")
        .filter_map(|v| v.parse().ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::HeaderName::from_static("x-requested-with"),
            header::HeaderName::from_static("x-bootstrap-token"),
            header::HeaderName::from_static("idempotency-key"),
        ]);
    let app = Router::new()
        .route("/api/teams", post(bootstrap))
        .route("/api/auth/join", post(join))
        .route("/api/auth/login", post(login))
        .route("/api/auth/refresh", post(refresh))
        .route_layer(middleware::from_fn_with_state(state.clone(), limit))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route(
            "/api/teams/{team_id}/invites",
            get(list_invites).post(invite),
        )
        .route("/api/teams/{team_id}/invites/{invite_id}", delete(revoke))
        .route(
            "/api/health/live",
            get(|| async { Json(json!({"status":"ok"})) }),
        )
        .route("/api/health", get(ready))
        .route("/api/health/ready", get(ready))
        .route(
            "/api/templates",
            get(|_: CurrentUser| async { Json(json!({"items":[]})) }),
        )
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{project_id}",
            get(get_project).put(update_project).delete(remove_project),
        )
        .route(
            "/api/projects/{project_id}/runs",
            get(list_runs).post(create_run),
        )
        .route("/api/projects/{project_id}/runs/{run_id}", get(get_run))
        .route(
            "/api/projects/{project_id}/losses",
            get(list_losses).post(create_loss),
        )
        .route(
            "/api/projects/{project_id}/losses/{loss_id}",
            put(update_loss).delete(remove_loss),
        )
        .route("/api/projects/{project_id}/acceptance-check", post(accept))
        .route(
            "/api/projects/{project_id}/acceptance-checks",
            get(list_checks),
        )
        .route(
            "/api/openapi.json",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    include_str!("../openapi.json"),
                )
            }),
        )
        .route("/api/docs", get(|| async { docs() }))
        .route(
            "/api",
            axum::routing::any(|| async { ApiError::not_found() }),
        )
        .route(
            "/api/{*rest}",
            axum::routing::any(|| async { ApiError::not_found() }),
        )
        .method_not_allowed_fallback(|| async {
            ApiError::new(405, "BAD_REQUEST", "Метод HTTP не поддерживается.")
        });
    let app = if let Some(dir) = &state.config.web_dir {
        app.fallback_service(tower_http::services::ServeDir::new(dir))
    } else {
        app.fallback(|| async { ApiError::not_found() })
    };
    app.layer(cors)
        .layer(middleware::from_fn_with_state(state.clone(), context))
        .with_state(state)
}

fn docs() -> Html<&'static str> {
    Html(
        r#"<!doctype html><html lang="ru"><meta charset="utf-8"><title>Конструктор производства — API</title><link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css"><div id="swagger-ui"></div><script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script><script>SwaggerUIBundle({url:'/api/openapi.json',dom_id:'#swagger-ui'})</script></html>"#,
    )
}
