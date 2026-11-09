#!/usr/bin/env bash
# Remove build artifacts of SymoAI.
#
# Usage: scripts/cleanup.sh [--images] [--venv] [--all] [--dry-run] [--yes] [--help]
#   (default)   backend/target, frontend/dist, frontend/node_modules, Python
#               caches, *.retry files and log files in .run/
#   --images    also the container images of scripts/run.sh --mode containers
#               (localhost/symoai-backend, localhost/symoai-frontend) and their
#               intermediate build-stage images
#   --venv      also ./.venv (ansible-core from scripts/install-deps.sh)
#   --all       all of the above
#   --dry-run   only show what would be removed
#   --yes       do not ask for confirmation
#
# Never removed: sources, configuration and data – neither the database volume
# of the containers nor the host-mode database in .run/postgres.
# Everything removed here is recreated by scripts/build.sh / scripts/run.sh
# (and scripts/install-deps.sh --no-os for .venv).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/config.sh"   # paths.run_dir etc. from config.yaml
RUN_DIR="$SYMO_RUN_DIR"
IMAGES=0 VENV=0 DRY=0 YES=0
for arg in "$@"; do
    case "$arg" in
        --images) IMAGES=1 ;;
        --venv) VENV=1 ;;
        --all) IMAGES=1 VENV=1 ;;
        --dry-run) DRY=1 ;;
        --yes|-y) YES=1 ;;
        -h|--help) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

step() { printf '\n==> %s\n' "$*"; }
die()  { echo "error: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

# refuse while SymoAI is running from this checkout (binaries / node_modules in use)
for name in backend frontend; do
    f="$RUN_DIR/$name.pid"
    if [[ -f "$f" ]] && kill -0 "$(cat "$f")" 2>/dev/null; then
        die "SymoAI is running ($name, pid $(cat "$f")) – stop it first: make stop"
    fi
done

# ------------------------------------------------------------- collect
paths=()
add() { [[ -e "$1" ]] && paths+=("$1"); return 0; }
add "$ROOT/backend/target"
add "$ROOT/frontend/dist"
add "$ROOT/frontend/node_modules"
add "$ROOT/frontend/tsconfig.tsbuildinfo"
while IFS= read -r -d '' p; do paths+=("$p"); done < <(
    find "$ROOT" \( -path "$ROOT/.git" -o -path "$ROOT/.venv" -o -path "$ROOT/frontend/node_modules" -o -path "$ROOT/backend/target" \) -prune \
        -o \( -name __pycache__ -type d -o -name '*.retry' -type f \) -print0)
if [[ -d "$RUN_DIR" ]]; then
    while IFS= read -r -d '' p; do paths+=("$p"); done < <(find "$RUN_DIR" -maxdepth 1 -name '*.log' -type f -print0)
fi
[[ $VENV -eq 1 ]] && add "$ROOT/.venv"

CTR=()
if [[ $IMAGES -eq 1 ]]; then
    if have podman; then CTR=(podman); elif have docker; then CTR=(docker); fi
fi
images=()
if ((${#CTR[@]})); then
    for img in localhost/symoai-backend:latest localhost/symoai-frontend:latest; do
        "${CTR[@]}" image exists "$img" 2>/dev/null || "${CTR[@]}" image inspect "$img" >/dev/null 2>&1 && images+=("$img")
    done
    # intermediate build stages carry this label (see */Containerfile)
    while IFS= read -r id; do [[ -n "$id" ]] && images+=("$id"); done < <(
        "${CTR[@]}" images -q --filter label=org.symoai.build-stage=true 2>/dev/null | sort -u)
fi

if ((${#paths[@]} == 0 && ${#images[@]} == 0)); then
    echo "nothing to clean"
    exit 0
fi

# ---------------------------------------------------------------- show
step "To be removed"
for p in "${paths[@]}"; do
    printf '  %-8s %s\n' "$(du -sh "$p" 2>/dev/null | cut -f1)" "${p#"$ROOT"/}"
done
for i in "${images[@]}"; do
    printf '  %-8s image %s\n' "$("${CTR[@]}" image inspect --format '{{.Size}}' "$i" 2>/dev/null | numfmt --to=iec 2>/dev/null || echo '?')" "$i"
done
[[ $IMAGES -eq 1 && ${#CTR[@]} -eq 0 ]] && echo "  (no podman/docker found – images skipped)"

if [[ $DRY -eq 1 ]]; then echo; echo "(dry run – nothing removed)"; exit 0; fi
if [[ $YES -eq 0 ]]; then
    read -r -p $'\nRemove these? [y/N] ' answer
    [[ "$answer" == [yY]* ]] || { echo "aborted"; exit 1; }
fi

# -------------------------------------------------------------- remove
step "Removing"
for p in "${paths[@]}"; do
    rm -rf -- "$p" && echo "  removed ${p#"$ROOT"/}"
done
if ((${#images[@]})); then
    # containers of the images must be gone first
    # capture first: "cmd | grep -q" can fail under pipefail when grep exits early
    ctr_images="$("${CTR[@]}" ps -a --format '{{.Image}}' 2>/dev/null || true)"
    if grep -qE 'localhost/symoai-(backend|frontend)' <<<"$ctr_images"; then
        die "containers of the SymoAI images still exist – stop them first: make stop"
    fi
    for i in "${images[@]}"; do
        "${CTR[@]}" rmi -f "$i" >/dev/null 2>&1 && echo "  removed image $i" || echo "  could not remove image $i"
    done
fi
step "Done"
