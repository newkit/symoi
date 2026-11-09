use std::sync::Arc;
use symoi::{ansible::{self, Runner}, api, config::Config, db, executor::Executor, scheduler, AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")))
        .init();

    let config = Arc::new(Config::from_env()?);
    let pool = connect_db(&config.database_url).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    db::seed_default_tasks(&pool).await?;
    scheduler::recover_interrupted(&pool).await?;

    if !config.playbook_dir.join("cpu.yml").is_file() {
        anyhow::bail!("PLAYBOOK_DIR {} does not contain the playbooks", config.playbook_dir.display());
    }

    let executor = Executor::new(pool.clone(), Runner::from_config(&config), config.max_concurrent_runs);
    scheduler::start(pool.clone(), executor.clone());

    let state = AppState { pool, config: config.clone(), executor, net: symoi::capture::CaptureManager::new() };
    let app = api::router(state);
    let listener = tokio::net::TcpListener::bind(&config.bind_addr).await?;
    tracing::info!("Symoi listening on http://{}", config.bind_addr);
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

/// Connect to PostgreSQL, retrying for up to a minute (the database may still
/// be starting, e.g. when all services are started together as containers).
async fn connect_db(url: &str) -> anyhow::Result<sqlx::PgPool> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match sqlx::postgres::PgPoolOptions::new().max_connections(16).connect(url).await {
            Ok(pool) => return Ok(pool),
            Err(e) if attempt < 30 => {
                tracing::warn!("database not reachable yet (attempt {attempt}/30): {e}");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(anyhow::anyhow!("cannot connect to the database: {e}")),
        }
    }
}

/// Wait for Ctrl-C or SIGTERM, then stop running playbooks (they run in their
/// own process groups and would otherwise be left behind).
async fn shutdown() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("install SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("shutting down");
    let n = ansible::kill_all_running().await;
    if n > 0 {
        tracing::info!("terminated {n} running ansible-playbook process group(s)");
    }
}
