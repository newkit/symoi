#!/usr/bin/env bash
# Install the dependencies of SymoAI on the host that runs it.
#
# Usage: ./install-deps.sh [--yes] [--dry-run] [--no-os] [--no-python] [--with-postgres] [--help]
#   --yes        do not ask for confirmation (passes -y to the package manager)
#   --dry-run    only print what would be done
#   --no-os      skip OS packages (dnf / apt / zypper)
#   --no-python  skip the Python dependencies (requirements.txt)
#   --with-postgres  also install the PostgreSQL server (initdb, pg_ctl) for
#                ./run.sh --mode host (no containers)
#
# 1. OS packages via dnf (Fedora/RHEL/CentOS), apt (Debian/Ubuntu) or zypper
#    (openSUSE): Rust toolchain, Node.js/npm, ssh client, sshpass, Python,
#    podman-compose (unless docker compose is present), curl. Uses sudo if
#    not run as root.
# 2. Python dependencies (ansible-core) from requirements.txt into ./.venv;
#    run.sh and build.sh use ./.venv automatically.
# 3. Checks minimum versions (Rust >= 1.80, Node.js >= 20, Python >= 3.10).
#
# By default PostgreSQL runs as a container (docker-compose.yml), so no OS
# package is needed; use --with-postgres for ./run.sh --mode host.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
YES=0 DRY=0 DO_OS=1 DO_PY=1 WITH_PG=0
for arg in "$@"; do
    case "$arg" in
        --yes|-y) YES=1 ;;
        --dry-run) DRY=1 ;;
        --no-os) DO_OS=0 ;;
        --no-python) DO_PY=0 ;;
        --with-postgres) WITH_PG=1 ;;
        -h|--help) sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

MIN_RUST=1.80 MIN_NODE=20 MIN_PYTHON=3.10
VENV="$ROOT/.venv"

step() { printf '\n==> %s\n' "$*"; }
warn() { echo "warning: $*" >&2; }
die()  { echo "error: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
run()  { echo "+ $*"; [[ $DRY -eq 1 ]] || "$@"; }
# version_ge A B: A >= B
version_ge() { [[ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -1)" == "$2" ]]; }

SUDO=()
if [[ $(id -u) -ne 0 ]]; then
    if have sudo; then SUDO=(sudo); elif [[ $DO_OS -eq 1 && $DRY -eq 0 ]]; then die "not root and sudo not found – rerun as root or use --no-os"; fi
fi

# ------------------------------------------------------------ OS packages
compose_present() {
    have podman-compose || docker compose version >/dev/null 2>&1 || have docker-compose
}

install_os() {
    local pm pkgs=() yes=()
    if have dnf; then
        pm=dnf
        pkgs=(gcc rust cargo nodejs npm openssh-clients sshpass python3 python3-pip curl)
        [[ $WITH_PG -eq 1 ]] && pkgs+=(postgresql-server postgresql)
        [[ $YES -eq 1 ]] && yes=(-y)
    elif have apt-get; then
        pm=apt-get
        # build-essential: C linker for cargo; python3-venv for ./.venv
        pkgs=(build-essential rustc cargo nodejs npm openssh-client sshpass python3 python3-venv python3-pip curl)
        # binaries land in /usr/lib/postgresql/<version>/bin (run.sh finds them there)
        [[ $WITH_PG -eq 1 ]] && pkgs+=(postgresql)
        [[ $YES -eq 1 ]] && yes=(-y)
    elif have zypper; then
        pm=zypper
        pkgs=(gcc rust cargo nodejs-default npm-default openssh-clients sshpass python3 python3-pip curl)
        [[ $WITH_PG -eq 1 ]] && pkgs+=(postgresql-server postgresql)
        [[ $YES -eq 1 ]] && yes=(--non-interactive)
    else
        die "no supported package manager found (dnf, apt-get, zypper) – install manually, see requirements.txt"
    fi
    # containers are not needed for ./run.sh --mode host
    compose_present || [[ $WITH_PG -eq 1 ]] || pkgs+=(podman podman-compose)

    step "Installing OS packages with $pm"
    echo "packages: ${pkgs[*]}"
    case $pm in
        dnf)
            if grep -qiE '^ID="?(rhel|centos|rocky|almalinux|ol)' /etc/os-release 2>/dev/null; then
                echo "note: on RHEL and clones sshpass and podman-compose come from EPEL (dnf install epel-release)"
            fi
            run "${SUDO[@]}" dnf install "${yes[@]}" "${pkgs[@]}"
            ;;
        apt-get)
            run "${SUDO[@]}" apt-get update
            local env=()
            [[ $YES -eq 1 ]] && env=(env DEBIAN_FRONTEND=noninteractive)
            run "${SUDO[@]}" "${env[@]}" apt-get install "${yes[@]}" --no-install-recommends "${pkgs[@]}"
            ;;
        zypper)
            run "${SUDO[@]}" zypper "${yes[@]}" install "${pkgs[@]}"
            ;;
    esac
}

# ------------------------------------------------------- Python / Ansible
install_python() {
    have python3 || die "python3 not found – install it first (or run without --no-os)"
    step "Installing Python dependencies (requirements.txt) into $VENV"
    if [[ ! -x "$VENV/bin/python" ]]; then
        run python3 -m venv "$VENV"
    fi
    run "$VENV/bin/python" -m pip install --quiet --upgrade pip
    run "$VENV/bin/python" -m pip install --quiet -r "$ROOT/requirements.txt"
    [[ $DRY -eq 1 ]] || "$VENV/bin/ansible-playbook" --version | head -1
}

# ---------------------------------------------------------- version check
check_versions() {
    step "Checking versions"
    local ok=1 v
    check() { # name, found-version, minimum, hint
        if [[ -z "$2" ]]; then
            echo "  MISSING  $1 (need >= $3) – $4"; ok=0
        elif version_ge "$2" "$3"; then
            echo "  ok       $1 $2"
        else
            echo "  TOO OLD  $1 $2 (need >= $3) – $4"; ok=0
        fi
    }
    v=$(rustc --version 2>/dev/null | awk '{print $2}') || true
    check rustc "$v" "$MIN_RUST" "install a current toolchain with rustup: https://rustup.rs"
    v=$(node --version 2>/dev/null | tr -d v) || true
    check node "$v" "$MIN_NODE" "use NodeSource packages or your distribution's newer nodejs stream"
    v=$(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null) || true
    check python3 "$v" "$MIN_PYTHON" "install a newer python3"
    for tool in npm ssh ssh-keygen sshpass curl; do
        if have "$tool"; then echo "  ok       $tool"; else echo "  MISSING  $tool"; ok=0; fi
    done
    if compose_present; then echo "  ok       compose ($(have podman-compose && echo podman-compose || echo docker compose))"
    elif [[ $WITH_PG -eq 1 ]]; then echo "  -        no compose tool (fine for ./run.sh --mode host)"
    else echo "  MISSING  podman-compose / docker compose (or use --with-postgres and ./run.sh --mode host)"; ok=0; fi
    local pgbin=""
    if have initdb && have pg_ctl; then pgbin="$(dirname "$(command -v pg_ctl)")"
    else pgbin="$(ls -d /usr/lib/postgresql/*/bin /usr/pgsql-*/bin 2>/dev/null | sort -V -r | head -1 || true)"; fi
    if [[ -n "$pgbin" && -x "$pgbin/initdb" ]]; then echo "  ok       postgresql server ($pgbin)"
    elif [[ $WITH_PG -eq 1 ]]; then echo "  MISSING  postgresql server (initdb, pg_ctl)"; ok=0
    else echo "  -        postgresql server not installed (only needed for ./run.sh --mode host)"; fi
    if [[ -x "$VENV/bin/ansible-playbook" ]]; then
        echo "  ok       $("$VENV/bin/ansible-playbook" --version | head -1) (in .venv)"
    elif have ansible-playbook; then
        echo "  ok       $(ansible-playbook --version | head -1) (in PATH)"
    else
        echo "  MISSING  ansible-playbook – run without --no-python"; ok=0
    fi
    if [[ $ok -eq 1 ]]; then
        step "All dependencies present – next: ./run.sh"
    else
        step "Some dependencies are missing or too old (see above)"
        return 1
    fi
}

[[ $DRY -eq 1 ]] && echo "(dry run – nothing is changed)"
[[ $DO_OS -eq 1 ]] && install_os
[[ $DO_PY -eq 1 ]] && install_python
if [[ $DRY -eq 1 ]]; then exit 0; fi
check_versions
