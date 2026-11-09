#!/usr/bin/env bash
# Start SymoAI: PostgreSQL (docker-compose.yml), backend and frontend.
#
# Usage: ./run.sh [--release] [--db-only] [--help]
#   (default)   development: DB + backend (debug build) + Vite dev server with
#               hot reload            -> http://127.0.0.1:5173
#   --release   DB + release backend serving the built UI (both rebuilt
#               if sources changed)   -> http://127.0.0.1:8080
#   --db-only   only start the database and wait until it is ready
#
# Environment: DATABASE_URL (default postgres://symo:symo@127.0.0.1:55433/symoai),
#              BIND_ADDR (default 127.0.0.1:8080; dev mode needs port 8080 for the Vite proxy)
#
# Ctrl-C stops backend and frontend (running playbooks are terminated too).
# The database keeps running; stop it with: podman-compose down (or docker compose down)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE=dev
for arg in "$@"; do
    case "$arg" in
        --release) MODE=release ;;
        --db-only) MODE=db ;;
        -h|--help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

# Python dependencies installed by install-deps.sh (ansible-core)
[[ -x "$ROOT/.venv/bin/ansible-playbook" ]] && export PATH="$ROOT/.venv/bin:$PATH"

export DATABASE_URL="${DATABASE_URL:-postgres://symo:symo@127.0.0.1:55433/symoai}"
export BIND_ADDR="${BIND_ADDR:-127.0.0.1:8080}"
BACKEND_PORT="${BIND_ADDR##*:}"
FRONTEND_PORT=5173

step() { printf '\n==> %s\n' "$*"; }
die()  { echo "error: $*" >&2; exit 1; }
port_busy() { (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; }

# ---------------------------------------------------------------- database
compose() {
    if command -v podman-compose >/dev/null 2>&1; then podman-compose "$@"
    elif docker compose version >/dev/null 2>&1; then docker compose "$@"
    elif command -v docker-compose >/dev/null 2>&1; then docker-compose "$@"
    else die "need podman-compose, docker compose or docker-compose to start the database"
    fi
}

start_db() {
    step "Starting PostgreSQL"
    cd "$ROOT"
    local out
    if ! out=$(compose up -d 2>&1); then
        # rootless podman: an exhausted kernel keyring quota makes crun fail;
        # retry without a session keyring
        if grep -q "keyctl.*quota" <<<"$out"; then
            echo "kernel keyring quota exhausted – retrying with keyring disabled"
            local conf; conf="$(mktemp)"
            printf '[containers]\nkeyring = false\n' >"$conf"
            out=$(CONTAINERS_CONF_OVERRIDE="$conf" compose up -d 2>&1) || { echo "$out" >&2; rm -f "$conf"; die "could not start the database"; }
            rm -f "$conf"
        else
            echo "$out" >&2
            die "could not start the database"
        fi
    fi
    printf 'waiting for the database'
    for _ in $(seq 1 60); do
        if compose exec -T db pg_isready -q -U symo >/dev/null 2>&1; then
            echo " – ready"
            return
        fi
        printf '.'
        sleep 1
    done
    echo
    die "database did not become ready within 60s (check: compose logs db)"
}

# ------------------------------------------------------------ processes
PIDS=()
cleanup() {
    trap - EXIT INT TERM
    if ((${#PIDS[@]})); then
        echo
        step "Stopping backend/frontend"
        kill -TERM "${PIDS[@]}" 2>/dev/null || true
        # the backend terminates running playbooks before it exits
        for _ in $(seq 1 10); do
            kill -0 "${PIDS[@]}" 2>/dev/null || break
            sleep 0.5
        done
        kill -KILL "${PIDS[@]}" 2>/dev/null || true
    fi
    echo "Database is still running (stop it with: podman-compose down / docker compose down)."
}

# run NAME CMD...: start CMD in the background with prefixed output
run() {
    local name="$1"; shift
    "$@" > >(sed -u "s/^/[$name] /") 2>&1 &
    PIDS+=("$!")
}

check_ports() {
    for p in "$@"; do
        port_busy "$p" && die "port $p is already in use (is SymoAI already running?)"
    done
    return 0
}

# ------------------------------------------------------------------ main
command -v ansible-playbook >/dev/null 2>&1 || echo "warning: ansible-playbook not found – tasks will fail"

if [[ $MODE == db ]]; then
    start_db
    echo "DATABASE_URL=$DATABASE_URL"
    exit 0
fi

if [[ $MODE == dev ]]; then
    [[ $BACKEND_PORT == 8080 ]] || die "dev mode needs the backend on port 8080 (Vite proxy); use --release for other ports"
    check_ports "$BACKEND_PORT" "$FRONTEND_PORT"
else
    check_ports "$BACKEND_PORT"
fi

start_db

if [[ $MODE == dev ]]; then
    step "Building backend (debug)"
    (cd "$ROOT/backend" && cargo build --locked)
    BACKEND_BIN="$ROOT/backend/target/debug/symoai"
    if [[ ! -d "$ROOT/frontend/node_modules" ]]; then
        step "Installing frontend dependencies"
        (cd "$ROOT/frontend" && npm ci --no-audit --no-fund)
    fi
else
    step "Building backend (release, incremental)"
    (cd "$ROOT/backend" && cargo build --release --locked)
    BACKEND_BIN="$ROOT/backend/target/release/symoai"
    cd "$ROOT/frontend"
    if [[ ! -f dist/index.html ]] || [[ -n "$(find src index.html package.json vite.config.ts -newer dist/index.html -print -quit)" ]]; then
        step "Building frontend"
        [[ -d node_modules ]] || npm ci --no-audit --no-fund
        npm run build
    fi
fi

trap cleanup EXIT
trap 'exit 130' INT TERM

step "Starting backend on $BIND_ADDR"
cd "$ROOT/backend"
run backend "$BACKEND_BIN"

if [[ $MODE == dev ]]; then
    step "Starting frontend (Vite dev server) on port $FRONTEND_PORT"
    cd "$ROOT/frontend"
    # call vite directly (not via npm) so that stopping it really stops it
    run frontend ./node_modules/.bin/vite --host 127.0.0.1 --port "$FRONTEND_PORT" --strictPort
    URL="http://127.0.0.1:$FRONTEND_PORT"
else
    URL="http://127.0.0.1:$BACKEND_PORT"
fi

# wait for the backend to answer
for _ in $(seq 1 60); do
    if curl -fs "http://127.0.0.1:$BACKEND_PORT/api/health" >/dev/null 2>&1; then
        step "SymoAI is running: $URL   (Ctrl-C to stop)"
        break
    fi
    kill -0 "${PIDS[0]}" 2>/dev/null || die "backend exited during startup (see [backend] output above)"
    sleep 1
done

# stop everything as soon as one of the processes exits
wait -n "${PIDS[@]}" || true
echo "a process exited – shutting down"
