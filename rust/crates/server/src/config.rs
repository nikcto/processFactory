use std::{collections::HashSet, env};

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub pool_size: u32,
    pub auth_mode: String,
    pub jwt_secret: String,
    pub access_minutes: i64,
    pub refresh_days: i64,
    pub refresh_cookie: String,
    pub cookie_secure: bool,
    pub public_teams: bool,
    pub bootstrap_token: String,
    pub advisory_lock: i64,
    pub migrate: bool,
    pub demo_password: String,
    pub cors_origins: Vec<String>,
    pub bind: String,
    pub web_dir: Option<String>,
    pub rate_limit_enabled: bool,
    pub rate_limit_secret: String,
}
impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|key| env::var(key).ok())
    }
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let text = |k: &str, d: &str| get(k).unwrap_or_else(|| d.into());
        let integer = |k: &str, d: i64, min: i64, max: i64| -> Result<i64, String> {
            let n = text(k, &d.to_string())
                .parse::<i64>()
                .map_err(|_| format!("{k}: требуется целое число"))?;
            if !(min..=max).contains(&n) {
                return Err(format!("{k}: значение вне диапазона"));
            }
            Ok(n)
        };
        let boolean = |k: &str, d: bool| -> Result<bool, String> {
            match get(k).as_deref() {
                None => Ok(d),
                Some("true" | "True" | "1") => Ok(true),
                Some("false" | "False" | "0") => Ok(false),
                _ => Err(format!("{k}: требуется true/false")),
            }
        };
        let auth_mode = text("AUTH_MODE", "demo");
        if !["demo", "production"].contains(&auth_mode.as_str()) {
            return Err("AUTH_MODE должен быть demo или production".into());
        }
        let jwt_secret = text(
            "JWT_SECRET_KEY",
            "dev-insecure-secret-key-change-me-at-least-32-bytes",
        );
        if auth_mode == "production"
            && (jwt_secret.trim().len() < 32
                || jwt_secret.trim().chars().collect::<HashSet<_>>().len() < 8
                || [
                    "secret",
                    "changeme",
                    "change-me",
                    "dev-insecure-secret-key-change-me-at-least-32-bytes",
                    "your-secret-key",
                    "demo-insecure-jwt-secret-key-change-in-production-min-32-chars",
                ]
                .contains(&jwt_secret.trim().to_lowercase().as_str()))
        {
            return Err(
                "В режиме production требуется надёжный JWT_SECRET_KEY не менее 32 байт.".into(),
            );
        }
        if text("JWT_ALGORITHM", "HS256") != "HS256" {
            return Err("JWT_ALGORITHM должен быть HS256".into());
        }
        let database_url = text(
            "DATABASE_URL",
            "postgresql://postgres:postgres@localhost:5432/process_factory",
        )
        .trim()
        .replace("postgresql+psycopg://", "postgresql://");
        if !database_url.starts_with("postgresql://") {
            return Err("DATABASE_URL должен использовать PostgreSQL".into());
        }
        let cors_origins = match get("CORS_ORIGINS") {
            Some(v) => serde_json::from_str(&v)
                .map_err(|_| "CORS_ORIGINS должен быть JSON-массивом строк".to_owned())?,
            None => vec![
                "http://localhost:80".into(),
                "http://localhost:3000".into(),
                "http://localhost:5173".into(),
            ],
        };
        let refresh_cookie = text("REFRESH_COOKIE_NAME", "pf_refresh_token");
        if refresh_cookie.is_empty()
            || !refresh_cookie
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        {
            return Err("REFRESH_COOKIE_NAME должен быть непустым HTTP-токеном ASCII".into());
        }
        Ok(Self {
            database_url,
            pool_size: (integer("DB_POOL_SIZE", 5, 1, 100)?
                + integer("DB_MAX_OVERFLOW", 10, 0, 100)?) as u32,
            public_teams: auth_mode != "production" && boolean("ALLOW_PUBLIC_TEAM_CREATION", true)?,
            auth_mode,
            jwt_secret,
            access_minutes: integer("ACCESS_TOKEN_EXPIRE_MINUTES", 15, 1, 1440)?,
            refresh_days: integer("REFRESH_TOKEN_EXPIRE_DAYS", 7, 1, 90)?,
            refresh_cookie,
            cookie_secure: boolean("COOKIE_SECURE", false)?,
            bootstrap_token: text("BOOTSTRAP_TOKEN", ""),
            advisory_lock: integer("ADVISORY_LOCK_KEY", 7130001, i64::MIN, i64::MAX - 1)?,
            migrate: boolean("RUN_MIGRATIONS_ON_STARTUP", true)?,
            demo_password: text("DEMO_SEED_PASSWORD", ""),
            cors_origins,
            web_dir: get("PF_WEB_DIR").filter(|s| !s.trim().is_empty()),
            bind: text("PF_SERVER_BIND", "0.0.0.0:8000"),
            rate_limit_enabled: boolean("RATE_LIMIT_ENABLED", true)?,
            rate_limit_secret: text("RATE_LIMIT_SECRET_KEY", ""),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn production_rejects_default_secret() {
        assert!(Config::from_lookup(|k| (k == "AUTH_MODE").then(|| "production".into())).is_err())
    }
    #[test]
    fn cookie_name_is_valid_before_startup() {
        let config = |name: &str| {
            Config::from_lookup(|k| (k == "REFRESH_COOKIE_NAME").then(|| name.to_owned()))
        };
        for name in ["", "a b", "a\nb", "a=b", "a;b", "a,b", "имя"] {
            assert!(config(name).is_err());
        }
        let cfg = config("pf.refresh-token_1").unwrap();
        for raw in [None, Some("session")] {
            assert!(crate::auth::session_cookie(raw, &cfg).is_ok());
        }
    }
    #[test]
    fn python_url_is_supported() {
        let c = Config::from_lookup(|k| {
            (k == "DATABASE_URL").then(|| "postgresql+psycopg://a:b@localhost/db".into())
        })
        .unwrap();
        assert_eq!(c.database_url, "postgresql://a:b@localhost/db")
    }
}
