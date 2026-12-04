#!/usr/bin/env bash
# Install Symoi as a systemd *user* service that starts at boot.
#
# Usage: scripts/install-systemd.sh [install|uninstall|status] [run.sh options]
#   install   (default) write ~/.config/systemd/user/symoi.service, enable and
#             (re)start it, and enable lingering so it starts at boot without
#             a login. run.sh options are passed on, e.g. --release or
#             "--mode host" (default: dev mode, as `make run`).
#   uninstall stop and disable the service and remove the unit file (lingering
#             is left as it is: loginctl disable-linger)
#   status    systemctl --user status symoi
#
# A user service (not a system one) because Symoi runs with the user's
# rootless podman database, ansible installation and repository.
# Logs: journalctl --user -u symoi -f
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UNIT="$UNIT_DIR/symoi.service"

CMD=install
if [[ $# -gt 0 && $1 =~ ^(install|uninstall|status)$ ]]; then CMD=$1; shift; fi
case "${1:-}" in -h|--help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;; esac
ARGS="$*"
ARGS_SP="${ARGS:+ $ARGS}"   # leading space when set

case "$CMD" in
install)
    [[ "$ROOT" =~ [[:space:]%] ]] && { echo "error: the repository path must not contain spaces or %: $ROOT" >&2; exit 1; }
    [[ "$ARGS" =~ (^|[[:space:]])(-d|--detach)($|[[:space:]]) ]] && { echo "error: --detach does not work in a service" >&2; exit 1; }
    mkdir -p "$UNIT_DIR"
    sed -e "s|@ROOT@|$ROOT|g" -e "s|@ARGS@|$ARGS_SP|g" "$ROOT/scripts/systemd/symoi.service.in" >"$UNIT"
    echo "==> wrote $UNIT"
    if systemctl --user is-active -q symoi.service; then
        echo "==> already running – restarting with the new unit"
    else
        # a run.sh started by hand would block the ports
        if "$ROOT/scripts/run.sh" status 2>/dev/null | grep -q "backend: running"; then
            echo "error: Symoi is already running outside systemd – stop it first (Ctrl-C or scripts/run.sh stop)" >&2
            exit 1
        fi
    fi
    systemctl --user daemon-reload
    systemctl --user enable symoi.service
    systemctl --user restart symoi.service
    if [[ "$(loginctl show-user "$USER" -p Linger --value 2>/dev/null)" != yes ]]; then
        echo "==> enabling lingering for $USER (start at boot without a login)"
        loginctl enable-linger "$USER" || echo "warning: could not enable lingering – run: sudo loginctl enable-linger $USER"
    fi
    echo "==> done: systemctl --user status symoi   logs: journalctl --user -u symoi -f"
    ;;
uninstall)
    systemctl --user disable --now symoi.service 2>/dev/null || true
    rm -f "$UNIT"
    systemctl --user daemon-reload
    echo "==> removed $UNIT (database container keeps running: scripts/run.sh stop)"
    ;;
status)
    exec systemctl --user status symoi.service
    ;;
esac
