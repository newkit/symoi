#!/usr/bin/env bash
# Manage Symoi user accounts from the command line (uses config.yaml).
#
# Usage: scripts/user.sh list
#        scripts/user.sh add NAME ROLE            new user, prints a one-time password
#        scripts/user.sh reset-password NAME      new one-time password (e.g. all admins locked out)
#        scripts/user.sh set NAME ROLE < pwfile   create/update with a password from stdin
#        scripts/user.sh delete NAME
# ROLE: admin, operator or viewer. Container mode:
#   podman exec -it <project>_backend_1 symoi user …
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/config.sh"
case "${1:-}" in
    ""|-h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
esac
BIN="$ROOT/backend/target/release/symoi"
[[ -x "$ROOT/backend/target/debug/symoi" && ( ! -x "$BIN" || "$ROOT/backend/target/debug/symoi" -nt "$BIN" ) ]] && BIN="$ROOT/backend/target/debug/symoi"
if [[ ! -x "$BIN" ]]; then
    (cd "$ROOT/backend" && cargo build --locked --quiet)
    BIN="$ROOT/backend/target/debug/symoi"
fi
# the backend's migrations run first, so this also works on a fresh database
exec env RUST_LOG=warn "$BIN" user "$@"
