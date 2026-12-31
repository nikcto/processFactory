mod auth;
pub mod config;
pub mod error;
#[path = "../migrations/mod.rs"]
pub mod migrations;
mod projects;
mod rate_limit;
mod repository;
mod runs;
pub mod validation;
use config::Config;
use sqlx::PgPool;
use std::sync::Arc;
#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
    config: Arc<Config>,
    limiter: Arc<rate_limit::RateLimiter>,
}
impl AppState {
    pub fn new(pool: PgPool, config: Config) -> Self {
        Self {
            pool,
            config: Arc::new(config),
            limiter: Arc::default(),
        }
    }
}
mod routes;
pub use routes::router;
pub async fn initialize(pool: &PgPool, c: &Config) -> error::ApiResult<()> {
    if !c.migrate {
        return Ok(());
    }
    migrations::migrate(pool, c.advisory_lock).await?;
    if c.auth_mode != "demo" || c.demo_password.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(c.advisory_lock)
        .execute(&mut *tx)
        .await?;
    let marker=sqlx::query("INSERT INTO seed_history(seed_key,seed_version) VALUES ('demo-identities',1) ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
    if marker.rows_affected() > 0 {
        let hash = auth::hash_password(c.demo_password.clone()).await?;
        for (code, title, roles) in [
            (
                "team1",
                "Команда 1",
                &["leader", "analyst", "developer", "checker"][..],
            ),
            ("team2", "Команда 2", &["leader"][..]),
        ] {
            let id = uuid::Uuid::new_v4();
            let added = sqlx::query(
                "INSERT INTO teams(id,code,title) VALUES ($1,$2,$3) ON CONFLICT (code) DO NOTHING",
            )
            .bind(id)
            .bind(code)
            .bind(title)
            .execute(&mut *tx)
            .await?;
            if added.rows_affected() == 0 {
                continue;
            }
            for role in roles {
                sqlx::query("INSERT INTO users(id,team_id,login,role,password_hash) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (login) DO NOTHING")
        .bind(uuid::Uuid::new_v4())
        .bind(id)
        .bind(format!("{code}_{role}"))
        .bind(role)
        .bind(&hash).execute(&mut *tx).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}
#[cfg(test)]
mod tests;
