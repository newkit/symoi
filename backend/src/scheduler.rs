//! Periodic scheduling of tasks and data retention.

use crate::{db, executor::Executor, settings};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::{collections::HashMap, time::Duration};

const TICK: Duration = Duration::from_secs(15);
const CLEANUP_EVERY: Duration = Duration::from_secs(3600);
/// Number of log collections kept per server and path (logs are large).
pub const LOG_KEEP_PER_PATH: i64 = 50;

/// Mark runs that were interrupted by a restart as failed.
pub async fn recover_interrupted(pool: &PgPool) -> sqlx::Result<()> {
    let r = sqlx::query(
        "UPDATE task_runs SET status = 'failed', error = 'interrupted (backend restarted)', finished_at = now()
         WHERE status = 'running'",
    )
    .execute(pool)
    .await?;
    if r.rows_affected() > 0 {
        tracing::warn!("marked {} interrupted runs as failed", r.rows_affected());
    }
    Ok(())
}

pub fn start(pool: PgPool, executor: Executor) {
    tokio::spawn(async move {
        let mut last_cleanup: Option<std::time::Instant> = None;
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if let Err(e) = tick(&pool, &executor).await {
                tracing::error!("scheduler tick failed: {e:#}");
            }
            if last_cleanup.is_none_or(|t| t.elapsed() >= CLEANUP_EVERY) {
                last_cleanup = Some(std::time::Instant::now());
                if let Err(e) = cleanup(&pool).await {
                    tracing::error!("retention cleanup failed: {e:#}");
                }
            }
        }
    });
}

/// Whether a task with `interval_secs` is due given its last start time.
pub fn is_due(last_started: Option<DateTime<Utc>>, interval_secs: i64, now: DateTime<Utc>) -> bool {
    match last_started {
        None => true,
        Some(t) => (now - t).num_seconds() >= interval_secs,
    }
}

async fn tick(pool: &PgPool, executor: &Executor) -> anyhow::Result<()> {
    let settings = settings::load(pool).await?;
    let tasks = db::task_rows(pool).await?;
    let servers = db::server_rows(pool).await?;
    let last: Vec<(i64, i64, DateTime<Utc>)> =
        sqlx::query_as("SELECT task_id, server_id, max(started_at) FROM task_runs GROUP BY task_id, server_id")
            .fetch_all(pool)
            .await?;
    let last: HashMap<(i64, i64), DateTime<Utc>> = last.into_iter().map(|(t, s, at)| ((t, s), at)).collect();
    let now = Utc::now();

    for task in tasks.iter().filter(|t| t.enabled && t.periodic) {
        let interval = i64::from(task.interval_seconds.unwrap_or(settings.default_interval_seconds));
        for server in servers.iter().filter(|s| s.enabled && task.runs_on(s)) {
            if is_due(last.get(&(task.id, server.id)).copied(), interval, now)
                && !executor.is_running(task.id, server.id)
            {
                executor.spawn(task.clone(), server.clone());
            }
        }
    }
    Ok(())
}

pub async fn cleanup(pool: &PgPool) -> anyhow::Result<()> {
    let settings = settings::load(pool).await?;
    let days = settings.retention_days;
    let r1 = sqlx::query("DELETE FROM results WHERE collected_at < now() - make_interval(days => $1::int)")
        .bind(days)
        .execute(pool)
        .await?;
    let r2 = sqlx::query("DELETE FROM log_files WHERE collected_at < now() - make_interval(days => $1::int)")
        .bind(days)
        .execute(pool)
        .await?;
    let r3 = sqlx::query(
        "DELETE FROM log_files WHERE id IN (
            SELECT id FROM (
              SELECT id, row_number() OVER (PARTITION BY server_id, path ORDER BY collected_at DESC) AS rn
              FROM log_files) x
            WHERE rn > $1)",
    )
    .bind(LOG_KEEP_PER_PATH)
    .execute(pool)
    .await?;
    let r4 = sqlx::query(
        "DELETE FROM task_runs WHERE started_at < now() - make_interval(days => $1::int) AND status <> 'running'",
    )
    .bind(days)
    .execute(pool)
    .await?;
    let r5 = sqlx::query("DELETE FROM mutes WHERE muted_until IS NOT NULL AND muted_until <= now()")
        .execute(pool)
        .await?;
    let r6 = sqlx::query("DELETE FROM notification_log WHERE at < now() - make_interval(days => $1::int)")
        .bind(days)
        .execute(pool)
        .await?;
    let r7 = crate::macs::cleanup(pool, settings.mac_retention_days).await?;
    let total = r7
        + r1.rows_affected()
        + r2.rows_affected()
        + r3.rows_affected()
        + r4.rows_affected()
        + r5.rows_affected()
        + r6.rows_affected();
    if total > 0 {
        tracing::info!("retention cleanup removed {total} rows");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn due_logic() {
        let now = Utc::now();
        assert!(is_due(None, 600, now));
        assert!(!is_due(Some(now - Duration::seconds(599)), 600, now));
        assert!(is_due(Some(now - Duration::seconds(600)), 600, now));
        assert!(is_due(Some(now - Duration::days(1)), 600, now));
    }
}
