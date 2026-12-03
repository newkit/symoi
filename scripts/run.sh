#!/usr/bin/env bash
# Start / stop Symoi.
#
# Usage: scripts/run.sh [start|stop|status|logs] [options]
#
# Commands:
#   start               (default) start database, backend and frontend
#   stop                stop everything started by run.sh, in any mode: backend,
#                       frontend and database (data is kept)
#   status              show what is running
#   logs                follow the logs (container mode, or background processes)
#
# Options for start:
#   --mode dev          (default) database in a container, backend and Vite dev
#                       server (hot reload) on the system  -> http://127.0.0.1:5173
#   --mode host         everything on the system, no containers. Database: a private
#                       PostgreSQL cluster in .run/postgres (needs initdb/pg_ctl, see
#                       scripts/install-deps.sh --with-postgres), or an existing server if
#                       database.url is set in config.yaml -> http://127.0.0.1:5173
#   --mode containers   db, backend and frontend each in its own container; images
#                       are (re)built as needed            -> http://127.0.0.1:8080
#   --release           dev/host: release backend serving the built UI instead of
#                       the Vite dev server                -> http://127.0.0.1:8080
#   --db-only           only start the database
#   -d, --detach        run in the background, stop with scripts/run.sh stop
#
# Configuration: config.yaml (created from config.example.yaml on first use) –
# ports, database credentials, compose project, run directory. Environment
# variables override it (e.g. SYMO_BACKEND_PORT=9090; see config.example.yaml).
# The URLs above are the defaults.
# Without --detach, Ctrl-C stops backend and frontend; the database keeps running.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# config.yaml -> SYMO_* / DATABASE_URL / … (also used by the compose files and the backend)
source "$ROOT/scripts/lib/config.sh"
source "$ROOT/scripts/lib/node.sh"
RUN_DIR="$SYMO_RUN_DIR"
PROJECT="$SYMO_PROJECT"
COMPOSE_DB=(-p "$PROJECT" -f "$ROOT/docker-compose.yml")
COMPOSE_ALL=(-p "$PROJECT" -f "$ROOT/docker-compose.yml" -f "$ROOT/docker-compose.app.yml")
DB_HOST=$SYMO_DB_HOST
DB_PORT=$SYMO_DB_PORT
DB_USER=$SYMO_DB_USER
DB_NAME=$SYMO_DB_NAME
# database volume: <project>_symoi-pg, or the one created before the app was
# renamed from SymoAI (<project>_symoai-pg) so that existing data stays in use
if [[ -z "${SYMO_DB_VOLUME:-}" ]]; then
    SYMO_DB_VOLUME="${PROJECT}_symoi-pg"
    for ctr in podman docker; do
        if command -v "$ctr" >/dev/null 2>&1 && "$ctr" volume inspect "${PROJECT}_symoai-pg" >/dev/null 2>&1; then
            SYMO_DB_VOLUME="${PROJECT}_symoai-pg"
            break
        fi
    done
fi
export SYMO_DB_VOLUME
BACKEND_PORT=$SYMO_BACKEND_PORT
FRONTEND_PORT=$SYMO_FRONTEND_PORT
UI_PORT=$SYMO_UI_PORT
API_PORT=$SYMO_API_PORT
# address to reach a service locally: a wildcard bind address is reachable via loopback
reach() { case "$1" in 0.0.0.0|::|"[::]"|"") echo 127.0.0.1 ;; *) echo "$1" ;; esac; }
BACKEND_REACH="$(reach "$SYMO_BACKEND_HOST")"
FRONTEND_REACH="$(reach "$SYMO_FRONTEND_HOST")"
CONTAINERS_REACH="$(reach "$SYMO_CONTAINERS_HOST")"
# the Vite dev server proxies /api to the backend
export SYMO_BACKEND_URL="http://$BACKEND_REACH:$BACKEND_PORT"

CMD=start MODE=dev RELEASE=0 DB_ONLY=0 DETACH=0
for arg in "$@"; do
    case "$arg" in
        start|stop|status|logs) CMD=$arg ;;
        --mode=*) MODE=${arg#--mode=} ;;
        --mode) MODE=__next__ ;;
        --release) RELEASE=1 ;;
        --db-only) DB_ONLY=1 ;;
        -d|--detach) DETACH=1 ;;
        -h|--help) sed -n '2,31p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *)
            if [[ $MODE == __next__ ]]; then MODE=$arg
            else echo "unknown argument: $arg (see --help)" >&2; exit 2; fi ;;
    esac
done
case "$MODE" in
    dev|host|containers) ;;
    *) echo "invalid --mode '$MODE' (dev, host or containers)" >&2; exit 2 ;;
esac

# Python dependencies installed by install-deps.sh (ansible-core)
[[ -x "$ROOT/.venv/bin/ansible-playbook" ]] && export PATH="$ROOT/.venv/bin:$PATH"

# database.url (or DATABASE_URL from the environment) = existing external server
DB_EXPLICIT=0
[[ "$SYMO_DB_EXTERNAL" == 1 ]] && DB_EXPLICIT=1
export BIND_ADDR="$SYMO_BACKEND_HOST:$BACKEND_PORT"

step() { printf '\n==> %s\n' "$*"; }
info() { echo "    $*"; }
die()  { echo "error: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
port_busy() { (exec 3<>"/dev/tcp/${2:-127.0.0.1}/$1") 2>/dev/null; }
# check_ports HOST PORT...
check_ports() {
    local host="$1"; shift
    for p in "$@"; do
        port_busy "$p" "$host" && die "port $p is already in use (Symoi already running? see scripts/run.sh status / scripts/run.sh stop)"
    done
    return 0
}
mkdir -p "$RUN_DIR"

# ================================================================ compose
COMPOSE_TOOL=()
detect_compose() {
    if have podman-compose; then COMPOSE_TOOL=(podman-compose)
    elif docker compose version >/dev/null 2>&1; then COMPOSE_TOOL=(docker compose)
    elif have docker-compose; then COMPOSE_TOOL=(docker-compose)
    else return 1
    fi
}
compose() {
    ((${#COMPOSE_TOOL[@]})) || detect_compose || die "need podman-compose, docker compose or docker-compose (or use --mode host)"
    if [[ -n "${KEYRING_CONF:-}" ]]; then
        CONTAINERS_CONF_OVERRIDE="$KEYRING_CONF" "${COMPOSE_TOOL[@]}" "$@"
    else
        "${COMPOSE_TOOL[@]}" "$@"
    fi
}
# compose with a retry for rootless podman: an exhausted kernel keyring quota
# makes crun fail; the retry runs containers without a session keyring
compose_retry() {
    local log; log="$(mktemp)"
    set +e
    compose "$@" 2>&1 | tee "$log"
    local rc=${PIPESTATUS[0]}
    set -e
    if [[ $rc -ne 0 ]] && grep -q "keyctl.*quota" "$log"; then
        echo "kernel keyring quota exhausted – retrying with keyring disabled"
        KEYRING_CONF="$RUN_DIR/containers-nokeyring.conf"
        printf '[containers]\nkeyring = false\n' >"$KEYRING_CONF"
        export KEYRING_CONF
        compose "$@"
        rc=$?
    fi
    rm -f "$log"
    return "$rc"
}
containers_running() {
    detect_compose 2>/dev/null || return 1
    [[ -n "$(compose "${COMPOSE_ALL[@]}" ps -q 2>/dev/null)" ]]
}
wait_db_container() {
    printf '    waiting for the database'
    for _ in $(seq 1 60); do
        if compose "${COMPOSE_DB[@]}" exec -T db pg_isready -q -U "$DB_USER" >/dev/null 2>&1; then
            echo " – ready"; return
        fi
        printf '.'; sleep 1
    done
    echo; die "database did not become ready within 60s (see: scripts/run.sh logs)"
}
start_db_container() {
    step "Starting PostgreSQL (container, port $DB_PORT)"
    compose_retry "${COMPOSE_DB[@]}" up -d db >/dev/null || die "could not start the database container"
    wait_db_container
}

# ============================================================ system DB
PG_BIN=""
find_pg_bin() {
    local d
    if have pg_ctl && have initdb; then PG_BIN="$(dirname "$(command -v pg_ctl)")"; return 0; fi
    # Debian/Ubuntu: /usr/lib/postgresql/<ver>/bin, PGDG RPMs: /usr/pgsql-<ver>/bin
    for d in $(ls -d /usr/lib/postgresql/*/bin /usr/pgsql-*/bin 2>/dev/null | sort -V -r || true); do
        [[ -x "$d/pg_ctl" && -x "$d/initdb" ]] && { PG_BIN="$d"; return 0; }
    done
    return 1
}
PGDATA_DIR="$RUN_DIR/postgres"
PGDATA_SHOW="${PGDATA_DIR#"$ROOT"/}"
system_db_running() { [[ -f "$PGDATA_DIR/postmaster.pid" ]] && find_pg_bin && "$PG_BIN/pg_ctl" -D "$PGDATA_DIR" status >/dev/null 2>&1; }

wait_tcp() { # host port seconds
    for _ in $(seq 1 "$3"); do port_busy "$2" "$1" && return 0; sleep 1; done
    return 1
}

start_system_db() {
    if [[ $DB_EXPLICIT -eq 1 ]]; then
        # existing server given by the user: only wait until it is reachable
        local hostport host port
        hostport="$(sed -E 's#^[a-z]+://([^@/]*@)?([^/?]+).*#\2#' <<<"$DATABASE_URL")"
        host="${hostport%:*}"; port="${hostport##*:}"; [[ "$hostport" == *:* ]] || port=5432
        step "Using existing PostgreSQL from DATABASE_URL ($host:$port)"
        wait_tcp "$host" "$port" 30 || die "cannot reach PostgreSQL at $host:$port"
        info "reachable"
        return
    fi
    find_pg_bin || die "PostgreSQL server binaries (initdb, pg_ctl) not found – install them with
       scripts/install-deps.sh --with-postgres, or set DATABASE_URL to an existing server"
    step "Starting PostgreSQL on the system (private cluster in $PGDATA_SHOW, port $DB_PORT)"
    info "using $PG_BIN"
    if system_db_running; then info "already running"; return; fi
    check_ports "$(reach "$DB_HOST")" "$DB_PORT"
    if [[ ! -f "$PGDATA_DIR/PG_VERSION" ]]; then
        info "initializing database cluster"
        local pw; pw="$(mktemp)"; printf '%s\n' "$SYMO_DB_PASSWORD" >"$pw"
        "$PG_BIN/initdb" -D "$PGDATA_DIR" -U "$DB_USER" --pwfile="$pw" --auth=scram-sha-256 -E UTF8 >"$RUN_DIR/initdb.log" 2>&1 \
            || { rm -f "$pw"; cat "$RUN_DIR/initdb.log" >&2; die "initdb failed"; }
        rm -f "$pw"
    fi
    "$PG_BIN/pg_ctl" -D "$PGDATA_DIR" -l "$RUN_DIR/postgres.log" -w -t 60 \
        -o "-p $DB_PORT -c listen_addresses=$DB_HOST -k '$RUN_DIR'" start >/dev/null \
        || { tail -20 "$RUN_DIR/postgres.log" >&2; die "PostgreSQL did not start (see $RUN_DIR/postgres.log)"; }
    local psql=("$PG_BIN/psql" -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" -d postgres -tAq)
    local lit="${DB_NAME//\'/\'\'}" ident="${DB_NAME//\"/\"\"}"
    if [[ "$(PGPASSWORD="$SYMO_DB_PASSWORD" "${psql[@]}" -c "SELECT 1 FROM pg_database WHERE datname = '$lit'")" != 1 ]]; then
        PGPASSWORD="$SYMO_DB_PASSWORD" "${psql[@]}" -c "CREATE DATABASE \"$ident\"" || die "could not create database $DB_NAME"
        info "created database $DB_NAME"
    fi
    info "ready"
}

stop_system_db() {
    if system_db_running; then
        step "Stopping PostgreSQL ($PGDATA_SHOW)"
        "$PG_BIN/pg_ctl" -D "$PGDATA_DIR" -m fast -w stop >/dev/null && info "stopped"
    fi
}

# ======================================================= app processes
PIDS=()
pidfile() { echo "$RUN_DIR/$1.pid"; }
proc_alive() { local f; f="$(pidfile "$1")"; [[ -f "$f" ]] && kill -0 "$(cat "$f")" 2>/dev/null; }

# launch NAME DIR CMD...: foreground with prefixed output, or detached with a log file
launch() {
    local name="$1" dir="$2"; shift 2
    cd "$dir"
    if [[ $DETACH -eq 1 ]]; then
        nohup "$@" >>"$RUN_DIR/$name.log" 2>&1 </dev/null &
    else
        "$@" > >(sed -u "s/^/[$name] /") 2>&1 &
    fi
    echo "$!" >"$(pidfile "$name")"
    PIDS+=("$!")
    cd "$ROOT"
}

stop_proc() {
    local name="$1" f pid
    f="$(pidfile "$name")"
    [[ -f "$f" ]] || return 0
    pid="$(cat "$f")"
    if kill -0 "$pid" 2>/dev/null; then
        info "stopping $name (pid $pid)"
        kill -TERM "$pid" 2>/dev/null || true
        # the backend terminates running playbooks before it exits
        for _ in $(seq 1 20); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
        kill -KILL "$pid" 2>/dev/null || true
    fi
    rm -f "$f"
}

foreground_cleanup() {
    trap - EXIT INT TERM
    echo
    step "Stopping backend/frontend"
    stop_proc frontend
    stop_proc backend
    info "database keeps running – scripts/run.sh stop stops it too"
}

build_app() {
    if [[ $RELEASE -eq 0 ]]; then
        step "Building backend (debug)"
        (cd "$ROOT/backend" && cargo build --locked)
        BACKEND_BIN="$ROOT/backend/target/debug/symoi"
        ensure_node_modules "$ROOT/frontend" || die "installing the frontend dependencies failed"
    else
        step "Building backend (release, incremental)"
        (cd "$ROOT/backend" && cargo build --release --locked)
        BACKEND_BIN="$ROOT/backend/target/release/symoi"
        cd "$ROOT/frontend"
        ensure_node_modules "$ROOT/frontend" || die "installing the frontend dependencies failed"
        if [[ ! -f dist/index.html ]] || [[ -n "$(find src index.html package.json package-lock.json vite.config.ts -newer dist/index.html -print -quit)" ]]; then
            step "Building frontend"
            npm run build
        fi
        cd "$ROOT"
    fi
}

wait_backend() { # url
    for _ in $(seq 1 90); do
        curl -fs "http://$BACKEND_REACH:$BACKEND_PORT/api/health" >/dev/null 2>&1 && return 0
        proc_alive backend || die "backend exited during startup (see ${DETACH:+.run/backend.log}[backend] output)"
        sleep 1
    done
    die "backend did not answer within 90s"
}

start_app_on_system() {
    have ansible-playbook || echo "warning: ansible-playbook not found – tasks will fail (scripts/install-deps.sh)"
    proc_alive backend && die "backend is already running (scripts/run.sh stop)"
    check_ports "$BACKEND_REACH" "$BACKEND_PORT"
    [[ $RELEASE -eq 1 ]] || check_ports "$FRONTEND_REACH" "$FRONTEND_PORT"
    build_app

    if [[ $DETACH -eq 0 ]]; then
        trap foreground_cleanup EXIT
        trap 'exit 130' INT TERM
    fi
    step "Starting backend on $BIND_ADDR"
    launch backend "$ROOT/backend" "$BACKEND_BIN"
    local url="http://$BACKEND_REACH:$BACKEND_PORT"
    if [[ $RELEASE -eq 0 ]]; then
        step "Starting frontend (Vite dev server) on port $FRONTEND_PORT"
        # vite directly (not via npm) so that stopping it really stops it
        launch frontend "$ROOT/frontend" ./node_modules/.bin/vite --host "$SYMO_FRONTEND_HOST" --port "$FRONTEND_PORT" --strictPort
        url="http://$FRONTEND_REACH:$FRONTEND_PORT"
    fi
    wait_backend
    if [[ $RELEASE -eq 0 ]]; then
        # Vite needs a moment after the backend is up
        for _ in $(seq 1 30); do
            curl -fs -o /dev/null "http://$FRONTEND_REACH:$FRONTEND_PORT/" 2>/dev/null && break
            proc_alive frontend || die "frontend exited during startup"
            sleep 1
        done
    fi
    if [[ $DETACH -eq 1 ]]; then
        step "Symoi is running in the background: $url"
        info "logs: scripts/run.sh logs   stop: scripts/run.sh stop"
        return
    fi
    step "Symoi is running: $url   (Ctrl-C to stop)"
    # stop everything as soon as one of the processes exits
    wait -n "${PIDS[@]}" || true
    echo "a process exited – shutting down"
}

# ========================================================== containers
start_containers() {
    if containers_running && [[ -n "$(compose "${COMPOSE_ALL[@]}" ps -q backend 2>/dev/null)" ]]; then
        info "containers already running – rebuilding/restarting changed services"
    else
        check_ports "$CONTAINERS_REACH" "$UI_PORT" "$API_PORT"
    fi
    port_busy "$DB_PORT" && ! containers_running && die "port $DB_PORT is in use (system database from --mode host? scripts/run.sh stop)"
    step "Building images and starting containers (db, backend, frontend)"
    info "the first build takes several minutes"
    # .git is not in the image build context: pass the commit shown in the UI
    SYMO_GIT_COMMIT="$(git -C "$ROOT" rev-parse --short=7 HEAD 2>/dev/null || true)" \
        compose_retry "${COMPOSE_ALL[@]}" up -d --build || die "starting the containers failed"
    wait_db_container
    printf '    waiting for the backend'
    for _ in $(seq 1 120); do
        if curl -fs "http://$CONTAINERS_REACH:$UI_PORT/api/health" >/dev/null 2>&1; then echo " – ready"; break; fi
        printf '.'; sleep 1
    done
    curl -fs "http://$CONTAINERS_REACH:$UI_PORT/api/health" >/dev/null 2>&1 || die "UI/backend not reachable on port $UI_PORT (see scripts/run.sh logs)"
    step "Symoi is running in containers: http://$CONTAINERS_REACH:$UI_PORT   (API: http://$CONTAINERS_REACH:$API_PORT/api)"
    info "note: inside the backend container 'localhost' is the container itself – monitor"
    info "      the container host via its IP or host.containers.internal"
    if [[ $DETACH -eq 1 ]]; then
        info "logs: scripts/run.sh logs   stop: scripts/run.sh stop"
        return
    fi
    info "following logs – Ctrl-C stops the containers"
    trap 'echo; step "Stopping containers"; compose "${COMPOSE_ALL[@]}" down >/dev/null 2>&1; exit 0' INT TERM
    compose "${COMPOSE_ALL[@]}" logs -f || true
}

# ============================================================ commands
cmd_start() {
    echo "$MODE" >"$RUN_DIR/mode"
    if [[ $MODE == containers ]]; then
        if [[ $DB_ONLY -eq 1 ]]; then start_db_container; return; fi
        start_containers
        return
    fi
    if [[ $MODE == host ]]; then start_system_db; else start_db_container; fi
    if [[ $DB_ONLY -eq 1 ]]; then
        info "DATABASE_URL=$DATABASE_URL"
        return
    fi
    start_app_on_system
}

cmd_stop() {
    step "Stopping Symoi"
    stop_proc frontend
    stop_proc backend
    stop_system_db
    if detect_compose 2>/dev/null; then
        if [[ -n "$(compose "${COMPOSE_ALL[@]}" ps -q 2>/dev/null)" ]]; then
            step "Stopping containers (data volume is kept)"
            compose "${COMPOSE_ALL[@]}" down >/dev/null 2>&1 && info "stopped"
        fi
    fi
    rm -f "$RUN_DIR/mode"
    info "done"
}

cmd_status() {
    step "Symoi status (project $PROJECT)"
    [[ -f "$RUN_DIR/mode" ]] && info "last started mode: $(cat "$RUN_DIR/mode")"
    for p in backend frontend; do
        if proc_alive "$p"; then info "$p: running (pid $(cat "$(pidfile "$p")"))"; else info "$p: not running on the system"; fi
    done
    if system_db_running; then info "postgres ($PGDATA_SHOW): running on port $DB_PORT"; else info "postgres ($PGDATA_SHOW): not running"; fi
    if detect_compose 2>/dev/null; then
        local ps; ps="$(compose "${COMPOSE_ALL[@]}" ps 2>/dev/null | tail -n +2)"
        if [[ -n "$ps" ]]; then info "containers:"; sed 's/^/      /' <<<"$ps"; else info "containers: none"; fi
    fi
    info "config: $SYMO_CONFIG"
    local u
    for u in "http://$BACKEND_REACH:$BACKEND_PORT" "http://$CONTAINERS_REACH:$UI_PORT"; do
        if curl -fs "$u/api/version" >/dev/null 2>&1; then
            info "$u/api/version -> $(curl -fs "$u/api/version")"
            break
        fi
    done
}

cmd_logs() {
    if containers_running; then
        compose "${COMPOSE_ALL[@]}" logs -f
    else
        local files=()
        for f in backend frontend postgres; do [[ -f "$RUN_DIR/$f.log" ]] && files+=("$RUN_DIR/$f.log"); done
        ((${#files[@]})) || die "no logs found (logs are written in --detach mode and for the system database)"
        tail -n 50 -F "${files[@]}"
    fi
}

"cmd_$CMD"
