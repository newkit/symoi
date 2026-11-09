# shellcheck shell=bash
# Frontend dependencies: (re)install them when node_modules is missing or was
# installed from a different package-lock.json (e.g. after a git pull that
# added a package – otherwise Vite fails with "Failed to resolve import").
#
#   source scripts/lib/node.sh
#   ensure_node_modules "$ROOT/frontend"

# fingerprint of the lock file node_modules must match
lock_hash() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1/package-lock.json" | cut -d' ' -f1
    else
        shasum -a 256 "$1/package-lock.json" | cut -d' ' -f1
    fi
}

# 0 = node_modules was installed from the current package-lock.json
node_modules_current() {
    local dir=$1 stamp="$1/node_modules/.symoi-lock-hash"
    [[ -d "$dir/node_modules" && -f "$stamp" && "$(cat "$stamp")" == "$(lock_hash "$dir")" ]]
}

ensure_node_modules() {
    local dir=$1
    node_modules_current "$dir" && return 0
    if [[ -d "$dir/node_modules" ]]; then
        echo "==> Updating frontend dependencies (package-lock.json changed)"
    else
        echo "==> Installing frontend dependencies"
    fi
    (cd "$dir" && npm ci --no-audit --no-fund) || return 1
    lock_hash "$dir" >"$dir/node_modules/.symoi-lock-hash"
}
