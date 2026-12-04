#!/usr/bin/env bash
# Run the Symoi test suites with the settings from config.yaml.
#
# Usage: scripts/test.sh [backend|frontend|playbooks|config|all] [-- extra cargo test args]
#   backend    cargo test: unit, playbook (localhost), process and API tests.
#              The API test needs testing.database_url in config.yaml (a
#              throw-away database – its schema is wiped); skipped otherwise.
#              SYMO_TEST_TARGET=host:port:user:password enables the real
#              "Update server" test against a disposable SSH server.
#   frontend   vitest unit tests
#   playbooks  ansible syntax check of all playbooks
#   config     tests of the config loader (scripts/lib/config.py)
#   all        (default) all of the above
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/config.sh"
source "$ROOT/scripts/lib/node.sh"
[[ -x "$ROOT/.venv/bin/ansible-playbook" ]] && export PATH="$ROOT/.venv/bin:$PATH"

WHAT=all EXTRA=()
while (($#)); do
    case "$1" in
        backend|frontend|playbooks|config|all) WHAT=$1 ;;
        --) shift; EXTRA=("$@"); break ;;
        -h|--help) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown argument: $1 (see --help)" >&2; exit 2 ;;
    esac
    shift
done

step() { printf '\n==> %s\n' "$*"; }

t_config() {
    step "Config loader and script tests"
    python3 "$ROOT/scripts/lib/test_config.py"
    python3 "$ROOT/scripts/lib/test_node.py"
    python3 "$ROOT/scripts/lib/test_systemd.py"
}
t_playbooks() {
    step "Ansible syntax check"
    cd "$ROOT/ansible"
    for p in playbooks/*.yml; do
        ansible-playbook --syntax-check -i localhost, "$p" >/dev/null
        echo "ok  $p"
    done
}
t_frontend() {
    step "Frontend tests"
    cd "$ROOT/frontend"
    ensure_node_modules "$ROOT/frontend"
    npm test
}
t_backend() {
    step "Backend tests"
    [[ -n "$TEST_DATABASE_URL" ]] || echo "note: testing.database_url not set in config.yaml – API integration test will be skipped"
    cd "$ROOT/backend"
    cargo test --locked "${EXTRA[@]}"
}

case "$WHAT" in
    all) t_config; t_playbooks; t_frontend; t_backend ;;
    *) "t_$WHAT" ;;
esac
step "Tests passed"
