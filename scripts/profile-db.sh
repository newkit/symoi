#!/usr/bin/env bash
# Throw-away database with long synthetic history, for profiling queries such
# as the status evaluation against realistic data volumes.
#
# Usage: scripts/profile-db.sh create [--days N] [--name DB]   (default: 30 days, symoi_profile)
#        scripts/profile-db.sh drop [--name DB]
#
# `create` copies the dev database (schema, servers, tasks, results, runs) and
# then fills N days of history: the newest real result / successful run per
# (server, kind) is repeated back in time at the task's interval (cpu 30 s;
# packages, updates, os_info, logs 3600 s; everything else 600 s). Runs the
# SQL inside the database container (scripts/run.sh --mode dev / containers).
# The dev database itself is only read. Profile with e.g.
#   podman exec -it <db container> psql -U symo -d symoi_profile
#   EXPLAIN (ANALYZE, BUFFERS) SELECT …
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/config.sh"

die() { echo "error: $*" >&2; exit 1; }

CMD="${1:-}"; shift || true
DAYS=30
NAME=symoi_profile
while [[ $# -gt 0 ]]; do
    case "$1" in
        --days) DAYS="${2:?--days needs a number}"; shift 2 ;;
        --name) NAME="${2:?--name needs a database name}"; shift 2 ;;
        -h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
done
[[ "$DAYS" =~ ^[0-9]+$ && "$DAYS" -ge 1 ]] || die "--days must be a positive number"
[[ "$NAME" =~ ^[a-z_][a-z0-9_]*$ ]] || die "--name must be a plain lower-case identifier"
[[ "$NAME" != "$SYMO_DB_NAME" ]] || die "refusing to use the dev database $SYMO_DB_NAME"

# the database container of the compose project (podman or docker)
ENGINE=""
for e in podman docker; do command -v "$e" >/dev/null 2>&1 && { ENGINE=$e; break; }; done
[[ -n "$ENGINE" ]] || die "needs podman or docker"
CONTAINER="$("$ENGINE" ps -q --filter "label=com.docker.compose.project=$SYMO_PROJECT" \
                            --filter "label=com.docker.compose.service=db" | head -1)"
[[ -n "$CONTAINER" ]] || die "database container of project $SYMO_PROJECT is not running – scripts/run.sh start --db-only"

psql_in() { "$ENGINE" exec -i "$CONTAINER" psql -v ON_ERROR_STOP=1 -q -U "$SYMO_DB_USER" "$@"; }

case "$CMD" in
    create)
        echo "==> Creating $NAME ($DAYS days of history) from $SYMO_DB_NAME"
        psql_in -d "$SYMO_DB_NAME" -c "DROP DATABASE IF EXISTS $NAME" -c "CREATE DATABASE $NAME"
        "$ENGINE" exec "$CONTAINER" sh -c "pg_dump -U '$SYMO_DB_USER' -d '$SYMO_DB_NAME' | psql -v ON_ERROR_STOP=1 -q -o /dev/null -U '$SYMO_DB_USER' -d '$NAME'"
        psql_in -d "$NAME" -v days="$DAYS" <<'SQL'
CREATE TEMP TABLE tr AS SELECT DISTINCT ON (server_id, kind) * FROM results ORDER BY server_id, kind, collected_at DESC;
CREATE TEMP TABLE tq AS SELECT DISTINCT ON (server_id, kind, task_id) * FROM task_runs WHERE status = 'success'
                        ORDER BY server_id, kind, task_id, started_at DESC;
CREATE TEMP TABLE iv AS
  SELECT k, CASE WHEN k = 'cpu' THEN 30 WHEN k IN ('packages', 'updates', 'os_info', 'logs') THEN 3600 ELSE 600 END AS s
  FROM (SELECT kind AS k FROM results UNION SELECT kind FROM task_runs) x;
INSERT INTO results (server_id, task_id, run_id, kind, collected_at, data)
  SELECT tr.server_id, tr.task_id, NULL, tr.kind, now() - make_interval(secs => g * iv.s), tr.data
  FROM tr JOIN iv ON iv.k = tr.kind, generate_series(1, (:days * 86400) / iv.s) g;
INSERT INTO task_runs (task_id, server_id, kind, status, unreachable, error, output, started_at, finished_at, duration_ms)
  SELECT tq.task_id, tq.server_id, tq.kind, 'success', false, NULL, tq.output,
         now() - make_interval(secs => g * iv.s), now() - make_interval(secs => g * iv.s - 2), 2000
  FROM tq JOIN iv ON iv.k = tq.kind, generate_series(1, (:days * 86400) / iv.s) g;
ANALYZE;
SQL
        psql_in -d "$NAME" -c "SELECT relname AS table, n_live_tup AS rows, pg_size_pretty(pg_total_relation_size(relid)) AS size
                               FROM pg_stat_user_tables WHERE relname IN ('results', 'task_runs') ORDER BY relname"
        echo "==> Done – profile with: $ENGINE exec -it $CONTAINER psql -U $SYMO_DB_USER -d $NAME"
        echo "    drop with:            scripts/profile-db.sh drop${NAME:+ --name $NAME}"
        ;;
    drop)
        psql_in -d "$SYMO_DB_NAME" -c "DROP DATABASE IF EXISTS $NAME"
        echo "==> Dropped $NAME"
        ;;
    *) die "usage: scripts/profile-db.sh create [--days N] [--name DB] | drop [--name DB]" ;;
esac
