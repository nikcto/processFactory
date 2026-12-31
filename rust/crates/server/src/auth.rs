//! Authentication services; PostgreSQL owns session state and serialization.
use crate::{
    AppState,
    config::Config,
    error::{ApiError, ApiResult},
};
use argon2::{
    Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version,
    password_hash::{PasswordHash, SaltString},
};
use axum::http::{HeaderMap, HeaderValue};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use hmac::{Hmac, Mac};
use jsonwebtoken::{Algorithm as JwtAlgorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row, postgres::PgRow};
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub user_id: Uuid,
    pub team_id: Uuid,
    pub role: String,
}
#[derive(Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    team_id: Uuid,
    role: String,
    jti: String,
    #[serde(rename = "type")]
    kind: String,
    iat: i64,
    exp: i64,
}
pub fn is_role(role: &str) -> bool {
    matches!(role, "leader" | "analyst" | "developer" | "checker")
}
pub fn authorize(user: &CurrentUser, permission: &str) -> ApiResult<()> {
    let allowed = match permission {
        "invites:manage" | "projects:delete" => user.role == "leader",
        "projects:write" | "runs:write" | "losses:write" => {
            matches!(user.role.as_str(), "leader" | "analyst" | "developer")
        }
        "acceptance:check" => matches!(user.role.as_str(), "leader" | "analyst" | "checker"),
        "auth:me" | "templates:read" | "projects:read" | "runs:read" | "losses:read"
        | "acceptance:read" => is_role(&user.role),
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(ApiError::new(
            403,
            "FORBIDDEN_ROLE",
            "Недостаточно прав роли для выполнения действия.",
        ))
    }
}
pub fn hash_token(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}
fn random_token(len: usize) -> String {
    let mut bytes = vec![0; len];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}
fn password_hasher() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(65536, 3, 4, Some(32)).expect("fixed Argon2 parameters"),
    )
}
static PASSWORD_WORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
pub async fn hash_password(password: String) -> ApiResult<String> {
    let permit = PASSWORD_WORK.acquire().await.expect("static semaphore");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let salt = SaltString::generate(&mut OsRng);
        password_hasher()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|_| ApiError::new(500, "INTERNAL_ERROR", "Не удалось создать пароль."))
    })
    .await
    .map_err(|_| ApiError::new(500, "INTERNAL_ERROR", "Ошибка обработки пароля."))?
}
async fn verify_password(password: String, hash: Option<String>) -> ApiResult<(bool, bool)> {
    let permit = PASSWORD_WORK.acquire().await.expect("static semaphore");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        static DUMMY: OnceLock<String> = OnceLock::new();
        let present = hash.is_some();
        let value = hash.unwrap_or_else(|| {
            DUMMY
                .get_or_init(|| {
                    password_hasher()
                        .hash_password(
                            b"dummy-timing-equalization-password",
                            &SaltString::generate(&mut OsRng),
                        )
                        .expect("Argon2 hash")
                        .to_string()
                })
                .clone()
        });
        let Ok(parsed) = PasswordHash::new(&value) else {
            return (false, false);
        };
        let valid = password_hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
            && present;
        let rehash = valid
            && (parsed.algorithm.as_str() != "argon2id"
                || parsed.params.get_decimal("m") != Some(65536)
                || parsed.params.get_decimal("t") != Some(3)
                || parsed.params.get_decimal("p") != Some(4));
        (valid, rehash)
    })
    .await
    .map_err(|_| ApiError::new(500, "INTERNAL_ERROR", "Ошибка обработки пароля."))
}
fn encode_access(user: &CurrentUser, config: &Config) -> ApiResult<String> {
    let now = Utc::now().timestamp();
    jsonwebtoken::encode(
        &Header::new(JwtAlgorithm::HS256),
        &Claims {
            sub: user.user_id,
            team_id: user.team_id,
            role: user.role.clone(),
            jti: Uuid::new_v4().to_string(),
            kind: "access".into(),
            iat: now,
            exp: now + config.access_minutes * 60,
        },
        &EncodingKey::from_secret(config.jwt_secret.as_bytes()),
    )
    .map_err(|_| ApiError::new(500, "INTERNAL_ERROR", "Не удалось создать сессию."))
}
fn decode_access(raw: &str, config: &Config) -> ApiResult<CurrentUser> {
    let mut validation = Validation::new(JwtAlgorithm::HS256);
    validation.leeway = 0;
    validation.set_required_spec_claims(&["sub", "team_id", "role", "jti", "type", "iat", "exp"]);
    let token = jsonwebtoken::decode::<Claims>(
        raw,
        &DecodingKey::from_secret(config.jwt_secret.as_bytes()),
        &validation,
    )
    .map_err(|e| {
        if matches!(e.kind(), jsonwebtoken::errors::ErrorKind::ExpiredSignature) {
            ApiError::new(
                401,
                "AUTH_TOKEN_EXPIRED",
                "Срок действия токена авторизации истёк.",
            )
            .bearer()
        } else {
            ApiError::invalid_token().bearer()
        }
    })?;
    let c = token.claims;
    if c.exp <= Utc::now().timestamp() {
        return Err(ApiError::new(
            401,
            "AUTH_TOKEN_EXPIRED",
            "Срок действия токена авторизации истёк.",
        )
        .bearer());
    }
    if c.kind != "access" || !is_role(&c.role) || c.iat > Utc::now().timestamp() {
        return Err(ApiError::invalid_token().bearer());
    }
    Ok(CurrentUser {
        user_id: c.sub,
        team_id: c.team_id,
        role: c.role,
    })
}
pub async fn current(state: &AppState, headers: &HeaderMap) -> ApiResult<CurrentUser> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            ApiError::new(
                401,
                "AUTH_REQUIRED",
                "Требуется авторизация (отсутствует Bearer-токен).",
            )
            .bearer()
        })?;
    let (scheme, raw) = auth.split_once(' ').unwrap_or_default();
    if !scheme.eq_ignore_ascii_case("bearer") || raw.is_empty() {
        return Err(ApiError::new(401, "AUTH_REQUIRED", "Требуется авторизация.").bearer());
    }
    let user = decode_access(raw, &state.config)?;
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND team_id=$2 AND role=$3 AND is_active=TRUE)")
        .bind(user.user_id)
        .bind(user.team_id)
        .bind(&user.role).fetch_one(&state.pool).await?;
    if !exists {
        return Err(ApiError::invalid_token());
    }
    Ok(user)
}
pub fn csrf(headers: &HeaderMap) -> ApiResult<()> {
    if headers
        .get("x-requested-with")
        .and_then(|v| v.to_str().ok())
        != Some("XMLHttpRequest")
    {
        return Err(ApiError::new(
            401,
            "AUTH_REQUIRED",
            "Отсутствует обязательный заголовок безопасности X-Requested-With.",
        ));
    }
    Ok(())
}
pub fn cookie<'a>(headers: &'a HeaderMap, config: &Config) -> Option<&'a str> {
    headers
        .get_all("cookie")
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .find_map(|p| {
            let (k, v) = p.trim().split_once('=')?;
            (k == config.refresh_cookie && !v.is_empty()).then_some(v)
        })
}
pub fn session_cookie(raw: Option<&str>, config: &Config) -> ApiResult<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{}={}; HttpOnly; SameSite=Lax; Path=/api/auth; Max-Age={}{}",
        config.refresh_cookie,
        raw.unwrap_or(""),
        if raw.is_some() {
            config.refresh_days * 86400
        } else {
            0
        },
        if config.cookie_secure { "; Secure" } else { "" }
    ))
    .map_err(|_| ApiError::new(500, "INTERNAL_ERROR", "Некорректные настройки cookie."))
}
fn body_error(key: &str, code: &str, message: &str) -> ApiError {
    let mut err = ApiError::validation(&format!("body.{key}"), message);
    err.field_errors[0]["code"] = json!(code);
    err
}
pub fn fields(data: &Value, allowed: &[&str]) -> ApiResult<()> {
    let obj = data
        .as_object()
        .ok_or_else(|| ApiError::validation("body", "Ожидался JSON-объект."))?;
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(body_error(
                key,
                "EXTRA_FORBIDDEN",
                "Передано недопустимое лишнее поле.",
            ));
        }
    }
    Ok(())
}
pub fn text<'a>(data: &'a Value, key: &str, min: usize, max: usize) -> ApiResult<&'a str> {
    let val = data
        .get(key)
        .ok_or_else(|| body_error(key, "MISSING", "Обязательное поле не заполнено."))?
        .as_str()
        .ok_or_else(|| body_error(key, "STRING_TYPE", "Ожидалась строка."))?;
    let len = val.chars().count();
    if len < min {
        return Err(body_error(
            key,
            "STRING_TOO_SHORT",
            &format!("Минимальная длина поля — {min} симв."),
        ));
    }
    if len > max {
        return Err(body_error(
            key,
            "STRING_TOO_LONG",
            &format!("Максимальная длина поля — {max} симв."),
        ));
    }
    Ok(val)
}
pub fn number(data: &Value, key: &str, default: Option<i64>, min: i64, max: i64) -> ApiResult<i64> {
    let n = match data.get(key) {
        None => default,
        Some(v) => v.as_i64().or_else(|| {
            let token = v.as_number()?.as_str();
            if token.len() > 128 {
                return None;
            }
            let n = token.parse::<bigdecimal::BigDecimal>().ok()?;
            if !(-128..=128).contains(&n.fractional_digit_count()) {
                return None;
            }
            (min..=max).find(|value| n == *value)
        }),
    }
    .ok_or_else(|| body_error(key, "INT_TYPE", "Ожидалось целое число."))?;
    if !(min..=max).contains(&n) {
        return Err(body_error(
            key,
            "VALUE_ERROR",
            "Значение вне допустимого диапазона.",
        ));
    }
    Ok(n)
}
fn login_text<'a>(data: &'a Value, key: &str, team: bool) -> ApiResult<&'a str> {
    let val = text(data, key, 3, 64)?;
    if !val
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || (!team && c == b'.'))
    {
        return Err(body_error(
            key,
            "STRING_PATTERN_MISMATCH",
            "Значение не соответствует допустимому формату.",
        ));
    }
    Ok(val)
}
pub async fn profile(conn: &mut PgConnection, user_id: Uuid) -> ApiResult<Value> {
    sqlx::query_scalar("SELECT jsonb_build_object('id',u.id,'login',u.login,'team_id',t.id,'team_code',t.code,'team_title',t.title,'role',u.role) FROM users u JOIN teams t ON t.id=u.team_id WHERE u.id=$1 AND u.is_active=TRUE")
        .bind(user_id).fetch_optional(conn).await?.ok_or_else(ApiError::invalid_token)
}
fn row_user(row: &PgRow) -> CurrentUser {
    CurrentUser {
        user_id: row.get("id"),
        team_id: row.get("team_id"),
        role: row.get("role"),
    }
}
pub struct Session {
    pub body: Value,
    pub refresh: String,
    pub refresh_id: Uuid,
}
async fn issue(
    conn: &mut PgConnection,
    user: &CurrentUser,
    config: &Config,
    family: Option<Uuid>,
) -> ApiResult<Session> {
    let raw = random_token(48);
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO refresh_tokens (id,user_id,family_id,token_hash,expires_at) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(user.user_id)
        .bind(family.unwrap_or_else(Uuid::new_v4))
        .bind(hash_token(&raw))
        .bind(Utc::now()+Duration::days(config.refresh_days)).execute(&mut *conn).await?;
    let token = encode_access(user, config)?;
    Ok(Session {
        body: json!({"access_token":token,"token_type":"bearer","expires_in":config.access_minutes*60,"user":profile(conn,user.user_id).await?}),
        refresh: raw,
        refresh_id: id,
    })
}
fn equal_secret(left: &str, right: &str) -> bool {
    let mut mac = Hmac::<Sha256>::new_from_slice(b"pf-bootstrap-constant-time-comparison")
        .expect("HMAC accepts key");
    mac.update(left.as_bytes());
    let expected = mac.finalize().into_bytes();
    let mut check = Hmac::<Sha256>::new_from_slice(b"pf-bootstrap-constant-time-comparison")
        .expect("HMAC accepts key");
    check.update(right.as_bytes());
    check.verify_slice(&expected).is_ok()
}
pub async fn bootstrap(state: &AppState, headers: &HeaderMap, data: Value) -> ApiResult<Session> {
    fields(
        &data,
        &["team_code", "team_title", "leader_login", "password"],
    )?;
    let code = login_text(&data, "team_code", true)?;
    let title = text(&data, "team_title", 1, 200)?;
    crate::validation::guard_json(&json!(title))?;
    let login = login_text(&data, "leader_login", false)?;
    let pw = text(&data, "password", 8, 128)?;
    let config = &state.config;
    if !config.public_teams
        && (config.bootstrap_token.is_empty()
            || !equal_secret(
                headers
                    .get("x-bootstrap-token")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or(""),
                &config.bootstrap_token,
            ))
    {
        return Err(ApiError::new(
            403,
            "REGISTRATION_DISABLED",
            "Создание команды отключено.",
        ));
    }
    let hashed = hash_password(pw.into()).await?;
    let mut tx = state.pool.begin().await?;
    if config.auth_mode == "production" {
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(config.advisory_lock + 1)
            .execute(&mut *tx)
            .await?;
        let any: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM teams)")
            .fetch_one(&mut *tx)
            .await?;
        if any {
            return Err(ApiError::new(
                403,
                "REGISTRATION_DISABLED",
                "Первоначальная команда уже создана.",
            ));
        }
    }
    let user = CurrentUser {
        user_id: Uuid::new_v4(),
        team_id: Uuid::new_v4(),
        role: "leader".into(),
    };
    sqlx::query("INSERT INTO teams(id,code,title) VALUES ($1,$2,$3)")
        .bind(user.team_id)
        .bind(code)
        .bind(title)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO users(id,team_id,login,password_hash,role) VALUES ($1,$2,$3,$4,'leader')",
    )
    .bind(user.user_id)
    .bind(user.team_id)
    .bind(login)
    .bind(hashed)
    .execute(&mut *tx)
    .await?;
    let session = issue(&mut tx, &user, config, None).await?;
    tx.commit().await?;
    Ok(session)
}
pub async fn join(state: &AppState, data: Value) -> ApiResult<Session> {
    fields(&data, &["invite_code", "login", "password"])?;
    let raw = text(&data, "invite_code", 8, 256)?;
    let login = login_text(&data, "login", false)?;
    let password = text(&data, "password", 8, 128)?;
    let hashed = hash_password(password.into()).await?;
    let mut tx = state.pool.begin().await?;
    let invite = sqlx::query("SELECT * FROM invites WHERE code_hash=$1 FOR UPDATE")
        .bind(hash_token(raw))
        .fetch_optional(&mut *tx)
        .await?;
    let invalid = || ApiError::new(400, "AUTH_INVITE_INVALID", "Приглашение недействительно.");
    let inv = invite.ok_or_else(invalid)?;
    if inv
        .get::<Option<chrono::DateTime<Utc>>, _>("revoked_at")
        .is_some()
        || inv.get::<chrono::DateTime<Utc>, _>("expires_at") <= Utc::now()
        || inv.get::<i32, _>("used_count") >= inv.get::<i32, _>("max_uses")
    {
        return Err(invalid());
    }
    let user = CurrentUser {
        user_id: Uuid::new_v4(),
        team_id: inv.get("team_id"),
        role: inv.get("role"),
    };
    sqlx::query("UPDATE invites SET used_count=used_count+1 WHERE id=$1")
        .bind(inv.get::<Uuid, _>("id"))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO users(id,team_id,login,password_hash,role) VALUES ($1,$2,$3,$4,$5)")
        .bind(user.user_id)
        .bind(user.team_id)
        .bind(login)
        .bind(hashed)
        .bind(&user.role)
        .execute(&mut *tx)
        .await?;
    let result = issue(&mut tx, &user, &state.config, None).await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn login(state: &AppState, data: Value) -> ApiResult<Session> {
    fields(&data, &["login", "password"])?;
    let login = login_text(&data, "login", false)?;
    let password = text(&data, "password", 1, 128)?;
    if state.config.rate_limit_enabled {
        state.limiter.ensure_login(login, &state.config).await?
    }
    let row = sqlx::query("SELECT * FROM users WHERE login=$1 AND is_active=TRUE")
        .bind(login)
        .fetch_optional(&state.pool)
        .await?;
    let (valid, rehash) = verify_password(
        password.into(),
        row.as_ref().map(|r| r.get("password_hash")),
    )
    .await?;
    if !valid {
        if state.config.rate_limit_enabled {
            state.limiter.failed_login(login, &state.config).await
        }
        return Err(ApiError::new(
            401,
            "AUTH_INVALID_CREDENTIALS",
            "Неверный логин или пароль.",
        ));
    }
    let user = row_user(&row.ok_or_else(ApiError::invalid_token)?);
    state.limiter.clear_login(login, &state.config).await;
    let mut tx = state.pool.begin().await?;
    if rehash {
        let hashed = hash_password(password.into()).await?;
        sqlx::query("UPDATE users SET password_hash=$1 WHERE id=$2")
            .bind(hashed)
            .bind(user.user_id)
            .execute(&mut *tx)
            .await?;
    }
    let result = issue(&mut tx, &user, &state.config, None).await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn refresh(state: &AppState, headers: &HeaderMap) -> ApiResult<Session> {
    csrf(headers)?;
    let raw = cookie(headers, &state.config).ok_or_else(ApiError::invalid_token)?;
    let hash = hash_token(raw);
    let mut tx = state.pool.begin().await?;
    let candidate = sqlx::query("SELECT user_id FROM refresh_tokens WHERE token_hash=$1")
        .bind(&hash)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::invalid_token)?;
    // A user lock serializes ancestor reuse, descendant refresh and family logout.
    let user_row = sqlx::query("SELECT * FROM users WHERE id=$1 FOR UPDATE")
        .bind(candidate.get::<Uuid, _>("user_id"))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::invalid_token)?;
    let token = sqlx::query("SELECT * FROM refresh_tokens WHERE token_hash=$1")
        .bind(hash)
        .fetch_one(&mut *tx)
        .await?;
    let family: Uuid = token.get("family_id");
    if token
        .get::<Option<chrono::DateTime<Utc>>, _>("revoked_at")
        .is_some()
    {
        sqlx::query("UPDATE refresh_tokens SET revoked_at=now() WHERE family_id=$1")
            .bind(family)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Err(ApiError::new(
            401,
            "AUTH_REFRESH_REUSED",
            "Сессия отозвана после повторного использования токена.",
        ));
    }
    if token.get::<chrono::DateTime<Utc>, _>("expires_at") <= Utc::now() {
        return Err(ApiError::new(
            401,
            "AUTH_TOKEN_EXPIRED",
            "Срок действия сессии истёк.",
        ));
    }
    if !user_row.get::<bool, _>("is_active") {
        return Err(ApiError::invalid_token());
    }
    let user = row_user(&user_row);
    let result = issue(&mut tx, &user, &state.config, Some(family)).await?;
    sqlx::query("UPDATE refresh_tokens SET revoked_at=now(),replaced_by_id=$1 WHERE id=$2")
        .bind(result.refresh_id)
        .bind(token.get::<Uuid, _>("id"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn logout(state: &AppState, headers: &HeaderMap) -> ApiResult<()> {
    if let Some(raw) = cookie(headers, &state.config) {
        csrf(headers)?;
        let mut tx = state.pool.begin().await?;
        if let Some(row) =
            sqlx::query("SELECT user_id,family_id FROM refresh_tokens WHERE token_hash=$1")
                .bind(hash_token(raw))
                .fetch_optional(&mut *tx)
                .await?
        {
            sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
                .bind(row.get::<Uuid, _>("user_id"))
                .fetch_optional(&mut *tx)
                .await?;
            sqlx::query("UPDATE refresh_tokens SET revoked_at=now() WHERE family_id=$1")
                .bind(row.get::<Uuid, _>("family_id"))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}
pub async fn invite_create(
    state: &AppState,
    user: &CurrentUser,
    team: Uuid,
    data: Value,
) -> ApiResult<Value> {
    check_team(user, team)?;
    fields(&data, &["role", "expires_in_hours", "max_uses"])?;
    let role = text(&data, "role", 1, 32)?;
    if !is_role(role) {
        return Err(ApiError::validation(
            "body.role",
            "Указана недопустимая роль.",
        ));
    }
    let hours = number(&data, "expires_in_hours", Some(24), 1, 720)?;
    let uses = number(&data, "max_uses", Some(1), 1, 50)?;
    let raw = random_token(24);
    let mut tx = state.pool.begin().await?;
    let mut v:Value=sqlx::query_scalar("INSERT INTO invites(id,team_id,code_hash,role,max_uses,expires_at,created_by_user_id) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING to_jsonb(invites)-'code_hash'-'created_by_user_id'")
        .bind(Uuid::new_v4())
        .bind(team)
        .bind(hash_token(&raw))
        .bind(role)
        .bind(uses as i32)
        .bind(Utc::now()+Duration::hours(hours))
        .bind(user.user_id).fetch_one(&mut *tx).await?;
    v["invite_code"] = json!(raw);
    tx.commit().await?;
    Ok(v)
}
pub fn check_team(user: &CurrentUser, team: Uuid) -> ApiResult<()> {
    if user.team_id != team {
        return Err(ApiError::not_found());
    }
    authorize(user, "invites:manage")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invite_numbers_are_exact() {
        for (token, want) in [("24.0", 24), ("2e0", 2)] {
            let v: Value = serde_json::from_str(token).unwrap();
            assert_eq!(
                number(&json!({"max_uses":v}), "max_uses", None, 1, 50).unwrap(),
                want
            );
        }
        for token in ["2.00000000000000000001", "0", "51", "true"] {
            let v: Value = serde_json::from_str(token).unwrap();
            assert_eq!(
                number(&json!({"max_uses":v}), "max_uses", None, 1, 50)
                    .unwrap_err()
                    .field_errors[0]["field"],
                "body.max_uses"
            );
        }
    }
    #[test]
    fn permissions_are_deny_by_default() {
        let u = CurrentUser {
            user_id: Uuid::new_v4(),
            team_id: Uuid::new_v4(),
            role: "checker".into(),
        };
        assert!(authorize(&u, "acceptance:check").is_ok());
        assert!(authorize(&u, "projects:write").is_err());
        assert!(authorize(&u, "madeup").is_err())
    }
    #[test]
    fn jwt_requires_signature() {
        let c = Config::from_lookup(|_| None).unwrap();
        let user = CurrentUser {
            user_id: Uuid::new_v4(),
            team_id: Uuid::new_v4(),
            role: "leader".into(),
        };
        let t = encode_access(&user, &c).unwrap();
        assert_eq!(decode_access(&t, &c).unwrap().team_id, user.team_id);
        assert!(decode_access(&(t + "x"), &c).is_err())
    }
    #[tokio::test]
    async fn password_hash_is_python_compatible_argon2id() {
        let h = hash_password("a-good-password".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$v=19$m=65536,t=3,p=4$"));
        assert!(
            verify_password("a-good-password".into(), Some(h.clone()))
                .await
                .unwrap()
                .0
        );
        assert!(
            !verify_password("incorrect".into(), Some(h))
                .await
                .unwrap()
                .0
        )
    }
    #[test]
    fn cookie_and_csrf_are_strict() {
        let c = Config::from_lookup(|_| None).unwrap();
        let mut h = HeaderMap::new();
        h.insert(
            "cookie",
            HeaderValue::from_static("a=b; pf_refresh_token=abc"),
        );
        assert_eq!(cookie(&h, &c), Some("abc"));
        assert!(csrf(&h).is_err());
        h.insert(
            "x-requested-with",
            HeaderValue::from_static("XMLHttpRequest"),
        );
        assert!(csrf(&h).is_ok())
    }
}
