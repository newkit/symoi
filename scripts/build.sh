#!/usr/bin/env bash
# Build Symoi: frontend (Vite) and backend (Rust).
#
# Usage: scripts/build.sh [--debug] [--test] [--help]
#   --debug   build the backend in debug mode (default: release)
#   --test    also run the test suites (frontend vitest, backend cargo test,
#             playbook syntax check). Set testing.database_url in config.yaml to include the
#             API integration test (uses a throw-away database!).
#
# Results:
#   frontend/dist/                         built UI (served by the backend)
#   backend/target/{release,debug}/symoi  backend binary
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/config.sh"   # config.yaml (testing.database_url, …)
source "$ROOT/scripts/lib/node.sh"
PROFILE=release
RUN_TESTS=0

for arg in "$@"; do
    case "$arg" in
        --debug) PROFILE=debug ;;
        --test)  RUN_TESTS=1 ;;
        -h|--help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

# Python dependencies installed by install-deps.sh (ansible-core)
[[ -x "$ROOT/.venv/bin/ansible-playbook" ]] && export PATH="$ROOT/.venv/bin:$PATH"

step() { printf '\n==> %s\n' "$*"; }
need() { command -v "$1" >/dev/null 2>&1 || { echo "error: '$1' not found in PATH${2:+ ($2)}" >&2; exit 1; }; }

step "Checking prerequisites"
need npm "Node.js >= 20"
need cargo "Rust >= 1.80"
if [[ $RUN_TESTS -eq 1 ]]; then
    need ansible-playbook "ansible-core, needed for the playbook tests"
fi
for tool in ansible-playbook ssh sshpass ssh-keygen; do
    command -v "$tool" >/dev/null 2>&1 || echo "warning: '$tool' not found – needed at runtime by the backend"
done

step "Frontend: installing dependencies"
cd "$ROOT/frontend"
npm ci --no-audit --no-fund   # always a clean install here
lock_hash "$ROOT/frontend" >node_modules/.symoi-lock-hash   # run.sh / test.sh: up to date

if [[ $RUN_TESTS -eq 1 ]]; then
    step "Frontend: running tests"
    npm test
fi

step "Frontend: building (type check + vite build)"
npm run build

step "Backend: building ($PROFILE)"
cd "$ROOT/backend"
if [[ $PROFILE == release ]]; then
    cargo build --release --locked
else
    cargo build --locked
fi

if [[ $RUN_TESTS -eq 1 ]]; then
    step "Ansible: playbook syntax check"
    cd "$ROOT/ansible"
    for p in playbooks/*.yml; do
        ansible-playbook --syntax-check -i localhost, "$p" >/dev/null
        echo "ok  $p"
    done

    step "Backend: running tests"
    cd "$ROOT/backend"
    [[ -n "${TEST_DATABASE_URL:-}" ]] || echo "note: testing.database_url not set in config.yaml – API integration test will be skipped"
    if [[ $PROFILE == release ]]; then cargo test --release --locked; else cargo test --locked; fi
fi

step "Done"
echo "UI:      $ROOT/frontend/dist"
echo "Backend: $ROOT/backend/target/$PROFILE/symoi"
echo
echo "Run:     cd $ROOT/backend && DATABASE_URL=postgres://symo:symo@127.0.0.1:55433/symoi ./target/$PROFILE/symoi"
