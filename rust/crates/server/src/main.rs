use pf_server::{AppState, config::Config, initialize, router};
use sqlx::postgres::PgPoolOptions;
use std::net::SocketAddr;
#[tokio::main]
async fn main() -> Result<(), String> {
    let config = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(config.pool_size)
        .connect(&config.database_url)
        .await
        .map_err(|_| "Ошибка подключения к PostgreSQL.")?;
    initialize(&pool, &config).await.map_err(|e| e.detail)?;
    let listener = tokio::net::TcpListener::bind(&config.bind)
        .await
        .map_err(|e| e.to_string())?;
    let app = router(AppState::new(pool.clone(), config));
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .map_err(|e| e.to_string())?;
    pool.close().await;
    Ok(())
}
