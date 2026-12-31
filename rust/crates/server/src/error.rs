use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub detail: String,
    pub field_errors: Vec<Value>,
    pub meta: Box<Value>,
    pub headers: Box<HeaderMap>,
}
impl ApiError {
    pub fn new(status: u16, code: &str, detail: &str) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            code: code.into(),
            detail: detail.into(),
            field_errors: vec![],
            meta: Box::new(json!({})),
            headers: Box::default(),
        }
    }
    pub fn validation(field: &str, message: &str) -> Self {
        let mut e = Self::new(
            422,
            "VALIDATION_ERROR",
            "Ошибка валидации входных данных. Проверьте заполненные поля.",
        );
        e.field_errors
            .push(json!({"field":field,"message":message,"code":"VALUE_ERROR"}));
        e
    }
    pub fn not_found() -> Self {
        Self::new(404, "RESOURCE_NOT_FOUND", "Ресурс не найден.")
    }
    pub fn invalid_token() -> Self {
        Self::new(401, "AUTH_TOKEN_INVALID", "Недействительный токен сессии.")
    }
    pub fn conflict(version: i32, updated: impl ToString) -> Self {
        let mut e = Self::new(
            409,
            "VERSION_CONFLICT",
            "Документ изменён. Разрешите конфликт версий.",
        );
        *e.meta = json!({"server_version":version,"server_updated_at":updated.to_string()});
        e
    }
    pub fn bearer(mut self) -> Self {
        self.headers
            .insert("www-authenticate", HeaderValue::from_static("Bearer"));
        self
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status,*self.headers,Json(json!({"detail":self.detail,"code":self.code,"field_errors":self.field_errors,"meta":self.meta}))).into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::RowNotFound => Self::not_found(),
            sqlx::Error::Database(d) if d.is_unique_violation() => Self::new(
                409,
                "RESOURCE_ALREADY_EXISTS",
                "Ресурс с таким уникальным значением уже существует.",
            ),
            sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => Self::new(
                503,
                "SERVICE_UNAVAILABLE",
                "База данных временно недоступна.",
            ),
            _ => {
                eprintln!(
                    "database_error kind={}",
                    match e {
                        sqlx::Error::Database(_) => "database",
                        _ => "operation",
                    }
                );
                Self::new(500, "INTERNAL_ERROR", "Внутренняя ошибка сервера.")
            }
        }
    }
}
pub type ApiResult<T> = Result<T, ApiError>;
