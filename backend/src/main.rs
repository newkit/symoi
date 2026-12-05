use std::{io::Read, net::SocketAddr, sync::Arc};
use symoi::{ansible::{self, Runner}, api, auth, config::Config, db, executor::Executor, scheduler, AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")))
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = Arc::new(Config::from_env()?);
    let pool = connect_db(&config.database_url).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    if args.first().map(String::as_str) == Some("user") {
        return user_command(&pool, &args[1..]).await;
    }
    if let Some((user, pw)) = auth::ensure_initial_admin(&pool).await? {
        // stdout: shown in the terminal, `journalctl --user -u symoi` and `scripts/run.sh logs`
        println!("{}", auth::initial_login_banner(&user, &pw));
        tracing::warn!("the initial password of '{user}' is unchanged – it is printed above on every start until it is changed");
    }
    db::seed_default_tasks(&pool).await?;
    scheduler::recover_interrupted(&pool).await?;

    if !config.playbook_dir.join("cpu.yml").is_file() {
        anyhow::bail!("PLAYBOOK_DIR {} does not contain the playbooks", config.playbook_dir.display());
    }

    let executor = Executor::new(pool.clone(), Runner::from_config(&config), config.max_concurrent_runs);
    scheduler::start(pool.clone(), executor.clone());
    symoi::notify::start(pool.clone());

    let state = AppState { pool, config: config.clone(), executor, net: symoi::capture::CaptureManager::new() };
    let app = api::router(state);
    let listener = tokio::net::TcpListener::bind(&config.bind_addr).await?;
    tracing::info!("Symoi listening on http://{}", config.bind_addr);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

const USER_USAGE: &str = "usage:
  symoi user list
  symoi user add NAME ROLE           new user, prints a one-time password
  symoi user reset-password NAME     new one-time password, ends the sessions
  symoi user set NAME ROLE           create/update with the password read from
                                     stdin, no forced change (automation, tests)
  symoi user delete NAME             delete the account (not the last admin)
ROLE: admin, operator or viewer";

/// Account administration from the command line, e.g. when every admin is
/// locked out.
async fn user_command(pool: &sqlx::PgPool, args: &[String]) -> anyhow::Result<()> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let role = |r: &str| r.parse::<auth::Role>().map_err(anyhow::Error::msg);
    let user_id = |name: String| async move {
        let r: Option<(i64,)> = sqlx::query_as("SELECT id FROM users WHERE lower(username) = lower($1)").bind(&name).fetch_optional(pool).await?;
        r.map(|(id,)| id).ok_or_else(|| anyhow::anyhow!("no user '{name}'"))
    };
    match a.as_slice() {
        ["list"] => {
            let rows: Vec<(String, String, bool, bool)> =
                sqlx::query_as("SELECT username, role, disabled, must_change_password FROM users ORDER BY lower(username)").fetch_all(pool).await?;
            for (n, r, d, m) in rows {
                println!("{n}\t{r}{}{}", if d { "\tdisabled" } else { "" }, if m { "\tmust change password" } else { "" });
            }
        }
        ["add", name, r] => {
            auth::validate_username(name).map_err(anyhow::Error::msg)?;
            let pw = auth::random_password();
            sqlx::query("INSERT INTO users (username, password_hash, role, must_change_password) VALUES ($1, $2, $3, true)")
                .bind(name)
                .bind(auth::hash_password(&pw))
                .bind(role(r)?.as_str())
                .execute(pool)
                .await?;
            auth::audit(pool, None, None, "user_created", &format!("{name} ({r}, command line)")).await;
            println!("{name} / {pw}  (must be changed at the first login)");
        }
        ["reset-password", name] => {
            let id = user_id(name.to_string()).await?;
            let pw = auth::reset_password(pool, id).await?;
            sqlx::query("UPDATE users SET disabled = false WHERE id = $1").bind(id).execute(pool).await?;
            auth::audit(pool, None, None, "password_reset", &format!("{name} (command line)")).await;
            println!("{name} / {pw}  (must be changed at the next login)");
        }
        ["set", name, r] => {
            auth::validate_username(name).map_err(anyhow::Error::msg)?;
            let mut pw = String::new();
            std::io::stdin().read_to_string(&mut pw)?;
            let pw = pw.trim_end_matches(['\r', '\n']);
            auth::validate_password(name, pw).map_err(anyhow::Error::msg)?;
            sqlx::query(
                "INSERT INTO users (username, password_hash, role, must_change_password) VALUES ($1, $2, $3, false)
                 ON CONFLICT (lower(username)) DO UPDATE SET password_hash = $2, role = $3, must_change_password = false,
                   bootstrap_password = NULL, disabled = false",
            )
            .bind(name)
            .bind(auth::hash_password(pw))
            .bind(role(r)?.as_str())
            .execute(pool)
            .await?;
            auth::audit(pool, None, None, "user_set", &format!("{name} ({r}, command line)")).await;
            println!("{name} saved");
        }
        ["delete", name] => {
            let id = user_id(name.to_string()).await?;
            let (others,): (i64,) = sqlx::query_as(
                "SELECT count(*) FROM users WHERE role = 'admin' AND NOT disabled AND id <> $1",
            )
            .bind(id)
            .fetch_one(pool)
            .await?;
            let (role,): (String,) = sqlx::query_as("SELECT role FROM users WHERE id = $1").bind(id).fetch_one(pool).await?;
            anyhow::ensure!(role != "admin" || others > 0, "'{name}' is the last admin");
            sqlx::query("DELETE FROM users WHERE id = $1").bind(id).execute(pool).await?;
            auth::audit(pool, None, None, "user_deleted", &format!("{name} (command line)")).await;
            println!("{name} deleted");
        }
        _ => anyhow::bail!("{USER_USAGE}"),
    }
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
