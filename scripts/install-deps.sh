#!/usr/bin/env bash
# Install the dependencies of Symoi on the host that runs it.
#
# Usage: scripts/install-deps.sh [--yes] [--dry-run] [--no-os] [--no-python] [--with-postgres] [--help]
#   --yes        do not ask for confirmation (passes -y to the package manager)
#   --dry-run    only print what would be done
#   --no-os      skip OS packages (dnf / apt / zypper)
#   --no-python  skip the Python dependencies (requirements.txt)
#   --with-postgres  also install the PostgreSQL server (initdb, pg_ctl) for
#                scripts/run.sh --mode host (no containers)
#
# 1. OS packages via dnf (Fedora/RHEL/CentOS), apt (Debian/Ubuntu) or zypper
#    (openSUSE): Rust toolchain, Node.js/npm, ssh client, sshpass, net-snmp tools, Python,
#    podman-compose (unless docker compose is present), curl. Uses sudo if
#    not run as root.
# 2. Python dependencies (ansible-core) from requirements.txt into ./.venv;
#    run.sh and build.sh use ./.venv automatically.
# 3. Checks minimum versions (Rust >= 1.80, Node.js >= 20, Python >= 3.10).
#
# By default PostgreSQL runs as a container (docker-compose.yml), so no OS
# package is needed; use --with-postgres for scripts/run.sh --mode host.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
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
PYTHON=python3   # venv interpreter, selected in install_python()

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

# Interrupted or crashed updates can leave 0-byte index files in apt's list
# directory. As long as the InRelease file is unchanged, "apt-get update"
# reports "Hit" and keeps them, so apt-cache finds no candidate for any
# not-installed package and installs fail with unmet dependencies.
# (lock is a legitimately empty file.)
apt_lists_corrupt() {
    find /var/lib/apt/lists -maxdepth 1 -type f ! -name lock -size 0 -print -quit 2>/dev/null | grep -q .
}

PM="" AVAILABLE="" ASSUME_AVAILABLE=0 PIP_COMPOSE=0 QUERY_TIMEOUT=90
NOTES=()
note() { NOTES+=("$*"); echo "note: $*"; }

detect_pm() {
    if have dnf; then PM=dnf
    elif have apt-get; then PM=apt-get
    elif have zypper; then PM=zypper
    else die "no supported package manager found (dnf, apt-get, zypper) – install manually, see requirements.txt"
    fi
}

# Names of the given packages that the configured repositories provide (or
# that are installed). Sources differ (mirrors, missing components, EPEL, …),
# and "install" fails as a whole if a single package is unknown.
query_available() {
    case $PM in
        apt-get)
            # capture first: "cmd | grep -q" fails under pipefail when grep exits early
            local p out
            for p in "$@"; do
                out="$(apt-cache policy "$p" 2>/dev/null || true)"
                [[ "$out" =~ Candidate:\ [^\(] ]] && echo "$p"
            done ;;
        dnf)
            # time-limited: dnf can block on locks or slow metadata downloads
            timeout "$QUERY_TIMEOUT" dnf -q repoquery --qf '%{name}\n' "$@" 2>/dev/null || true
            rpm -q --qf '%{NAME}\n' "$@" 2>/dev/null | grep -v 'not installed' || true ;;
        zypper)
            timeout "$QUERY_TIMEOUT" zypper -q --non-interactive search --match-exact -t package "$@" 2>/dev/null \
                | awk -F'|' 'NR>2 { gsub(/ /, "", $2); if ($2 != "") print $2 }' | sort -u ;;
    esac
    return 0
}
available() { [[ $ASSUME_AVAILABLE -eq 1 ]] || grep -qxF "$1" <<<"$AVAILABLE"; }
# first available of the given packages
first_available() { local p; for p in "$@"; do available "$p" && { echo "$p"; return 0; }; done; return 1; }

install_os() {
    detect_pm
    local base=() yes=() candidates=() pkgs=() missing=() p engine
    case $PM in
        dnf)     base=(gcc rust cargo nodejs npm openssh-clients python3 python3-pip curl); [[ $YES -eq 1 ]] && yes=(-y) ;;
        # build-essential: C compiler/linker for cargo
        apt-get) base=(build-essential rustc cargo nodejs npm openssh-client python3 python3-pip curl); [[ $YES -eq 1 ]] && yes=(-y) ;;
        zypper)  base=(gcc rust cargo nodejs-default npm-default openssh-clients python3 python3-pip curl); [[ $YES -eq 1 ]] && yes=(--non-interactive) ;;
    esac

    step "Checking which packages the repositories provide ($PM)"
    if [[ $PM == apt-get ]]; then
        if [[ $DRY -eq 1 ]]; then echo "+ ${SUDO[*]} apt-get update   (skipped in dry run)"; else run "${SUDO[@]}" apt-get update -qq; fi
        if apt_lists_corrupt; then
            note "apt's package lists contain empty index files – deleting and re-downloading them"
            run "${SUDO[@]}" find /var/lib/apt/lists -maxdepth 1 -type f ! -name lock -size 0 -delete
            run "${SUDO[@]}" apt-get update -qq
        fi
    fi
    # python3.X-venv as fallback name for python3-venv (X from the python3 candidate)
    local pyver=""
    if [[ $PM == apt-get ]]; then
        pyver="$(apt-cache policy python3 2>/dev/null | awk '/Candidate/ {print $2}' | grep -oE '^[0-9]+\.[0-9]+' || true)"
    fi
    candidates=("${base[@]}" sshpass net-snmp-utils snmp python3-venv ${pyver:+python$pyver-venv} python3-virtualenv
                podman podman-compose docker docker.io moby-engine docker-compose docker-compose-plugin
                postgresql-server postgresql)
    echo "    (querying the repositories, at most ${QUERY_TIMEOUT}s)"
    AVAILABLE="$(query_available "${candidates[@]}" | sort -u)"
    # nothing beyond the installed packages known (query timed out / no package lists)
    local known_installed=""
    [[ $PM != apt-get ]] && known_installed="$(rpm -q --qf '%{NAME}\n' "${candidates[@]}" 2>/dev/null | grep -v 'not installed' | sort -u || true)"
    if [[ -z "$AVAILABLE" || ( $PM != apt-get && "$AVAILABLE" == "$known_installed" ) ]]; then
        ASSUME_AVAILABLE=1
        note "repository information not available (dry run, timeout or offline) – assuming all packages exist"
    fi

    for p in "${base[@]}"; do
        if available "$p"; then pkgs+=("$p"); else missing+=("$p"); fi
    done
    ((${#missing[@]})) && note "not in the configured repositories, skipped: ${missing[*]}"

    # sshpass: only needed for password authentication
    if available sshpass; then pkgs+=(sshpass)
    else note "sshpass is not available – servers can only use SSH key authentication"
        [[ $PM == dnf ]] && grep -qiE '^ID="?(rhel|centos|rocky|almalinux|ol)' /etc/os-release 2>/dev/null \
            && note "on RHEL and clones sshpass comes from EPEL: dnf install epel-release"
    fi

    # net-snmp command line tools: SNMP polling of switches (snmpget / snmpbulkwalk)
    if p="$(first_available net-snmp-utils snmp)"; then pkgs+=("$p")
    else note "the SNMP tools (net-snmp-utils / snmp) are not available – switches cannot be polled"
    fi

    # Python venv support (built into python3 on Fedora/openSUSE)
    if [[ $PM == apt-get ]]; then
        if p="$(first_available python3-venv ${pyver:+python$pyver-venv} python3-virtualenv)"; then
            pkgs+=("$p")
            [[ $p == python3-virtualenv ]] && note "python3-venv is not available – using virtualenv for ./.venv"
        else
            note "neither python3-venv nor python3-virtualenv is available – creating ./.venv may fail"
        fi
    fi

    # container tooling (not needed for scripts/run.sh --mode host)
    if ! compose_present && [[ $WITH_PG -eq 0 ]]; then
        if available podman; then
            pkgs+=(podman)
            if available podman-compose; then pkgs+=(podman-compose)
            else PIP_COMPOSE=1; note "podman-compose is not packaged – it will be installed with pip into ./.venv"
            fi
        elif engine="$(first_available docker.io docker moby-engine)"; then
            pkgs+=("$engine")
            if p="$(first_available docker-compose-plugin docker-compose)"; then pkgs+=("$p"); fi
            note "podman is not available – installing Docker ($engine) instead; add your user to the 'docker' group or run as root"
        else
            note "neither podman nor docker is available – use: scripts/install-deps.sh --with-postgres and scripts/run.sh --mode host"
        fi
    fi

    # PostgreSQL server for scripts/run.sh --mode host
    if [[ $WITH_PG -eq 1 ]]; then
        # Debian/Ubuntu: binaries land in /usr/lib/postgresql/<version>/bin (run.sh finds them there)
        if [[ $PM == apt-get ]]; then p=postgresql; else p=postgresql-server; fi
        if available "$p"; then pkgs+=("$p"); [[ $PM != apt-get ]] && available postgresql && pkgs+=(postgresql)
        else note "PostgreSQL server ($p) is not available – set DATABASE_URL to an existing server for --mode host"
        fi
    fi

    step "Installing OS packages with $PM"
    echo "packages: ${pkgs[*]}"
    case $PM in
        dnf) run "${SUDO[@]}" dnf install "${yes[@]}" "${pkgs[@]}" ;;
        apt-get)
            local env=()
            [[ $YES -eq 1 ]] && env=(env DEBIAN_FRONTEND=noninteractive)
            run "${SUDO[@]}" "${env[@]}" apt-get install "${yes[@]}" --no-install-recommends "${pkgs[@]}" ;;
        zypper) run "${SUDO[@]}" zypper "${yes[@]}" install "${pkgs[@]}" ;;
    esac
}

# ------------------------------------------------------- Python / Ansible
# Interpreter for ./.venv: python3 from PATH if it is new enough, otherwise
# the first versioned python3.X >= MIN_PYTHON. A pyenv default (or an old
# distro python3) is often too old for ansible-core (>= 3.10).
select_python() {
    local p v
    for p in python3 python3.13 python3.12 python3.11 python3.10; do
        have "$p" || continue
        v="$("$p" -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null || true)"
        if [[ -n "$v" ]] && version_ge "$v" "$MIN_PYTHON"; then echo "$p"; return 0; fi
    done
    return 1
}

make_venv() {
    if "$PYTHON" -c 'import venv, ensurepip' 2>/dev/null; then
        run "$PYTHON" -m venv "$VENV"
    elif have virtualenv; then
        run virtualenv -q -p "$PYTHON" "$VENV"
    elif "$PYTHON" -m virtualenv --version >/dev/null 2>&1; then
        run "$PYTHON" -m virtualenv -q "$VENV"
    elif [[ $DRY -eq 1 ]]; then
        run "$PYTHON" -m venv "$VENV"
    else
        die "cannot create $VENV: install the venv module for $PYTHON (Debian/Ubuntu: python3-venv)"
    fi
}

install_python() {
    have python3 || [[ $DRY -eq 1 ]] || die "python3 not found – install it first (or run without --no-os)"
    if PYTHON="$(select_python)"; then
        [[ "$PYTHON" == python3 ]] || note "python3 on PATH is older than $MIN_PYTHON – using $PYTHON for $VENV"
    else
        [[ $DRY -eq 1 ]] || die "no Python >= $MIN_PYTHON found (python3 is $(python3 --version 2>&1)) – ansible-core needs >= $MIN_PYTHON; use --no-python to skip"
        PYTHON=python3
    fi
    step "Installing Python dependencies (requirements.txt) into $VENV"
    # a .venv from an earlier run may be unusable: created with a too-old
    # Python, or its interpreter symlink now resolves to another minor version
    # (distro upgrade 3.13 -> 3.14: the packages stay in lib/python3.13 and
    # are no longer found – "No module named 'ansible'")
    local venv_py="" venv_cfg=""
    if [[ -x "$VENV/bin/python" ]]; then
        venv_py="$("$VENV/bin/python" -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null || true)"
    fi
    if [[ -f "$VENV/pyvenv.cfg" ]]; then
        venv_cfg="$(sed -nE 's/^version(_info)?[[:space:]]*=[[:space:]]*([0-9]+\.[0-9]+).*/\2/p' "$VENV/pyvenv.cfg" | head -1)"
    fi
    if [[ -e "$VENV" && -z "$venv_py" ]]; then
        note "$VENV has no working Python interpreter – recreating it with $PYTHON"
        run rm -rf "$VENV"
    elif [[ -n "$venv_py" ]] && ! version_ge "$venv_py" "$MIN_PYTHON"; then
        note "$VENV was created with Python $venv_py (< $MIN_PYTHON) – recreating it with $PYTHON"
        run rm -rf "$VENV"
    elif [[ -n "$venv_py" && -n "$venv_cfg" && "$venv_py" != "$venv_cfg" ]]; then
        note "$VENV was created with Python $venv_cfg but its interpreter is now Python $venv_py – recreating it with $PYTHON"
        run rm -rf "$VENV"
    fi
    [[ -x "$VENV/bin/python" ]] || make_venv
    run "$VENV/bin/python" -m pip install --quiet --upgrade pip
    run "$VENV/bin/python" -m pip install --quiet -r "$ROOT/requirements.txt"
    # podman without a packaged podman-compose: install it into the venv
    if [[ $PIP_COMPOSE -eq 1 ]] || { have podman && ! compose_present && [[ ! -x "$VENV/bin/podman-compose" ]]; }; then
        step "Installing podman-compose with pip into $VENV"
        run "$VENV/bin/python" -m pip install --quiet podman-compose
    fi
    [[ $DRY -eq 1 ]] || "$VENV/bin/ansible-playbook" --version | head -1
}

# ---------------------------------------------------------- version check
check_versions() {
    step "Checking versions"
    # tools installed into the venv (ansible, podman-compose) count, too
    [[ -d "$VENV/bin" ]] && PATH="$VENV/bin:$PATH"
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
    for tool in npm ssh ssh-keygen curl; do
        if have "$tool"; then echo "  ok       $tool"; else echo "  MISSING  $tool"; ok=0; fi
    done
    if have sshpass; then echo "  ok       sshpass"
    else echo "  WARN     sshpass missing – only SSH key authentication works (no passwords)"; fi
    if have snmpbulkwalk; then echo "  ok       net-snmp tools"
    else echo "  WARN     net-snmp tools missing (snmpget, snmpbulkwalk) – switches cannot be polled over SNMP"; fi
    if compose_present; then echo "  ok       compose ($(have podman-compose && echo podman-compose || echo docker compose))"
    elif [[ $WITH_PG -eq 1 ]]; then echo "  -        no compose tool (fine for scripts/run.sh --mode host)"
    else echo "  MISSING  podman-compose / docker compose (or use --with-postgres and scripts/run.sh --mode host)"; ok=0; fi
    local pgbin=""
    if have initdb && have pg_ctl; then pgbin="$(dirname "$(command -v pg_ctl)")"
    else pgbin="$(ls -d /usr/lib/postgresql/*/bin /usr/pgsql-*/bin 2>/dev/null | sort -V -r | head -1 || true)"; fi
    if [[ -n "$pgbin" && -x "$pgbin/initdb" ]]; then echo "  ok       postgresql server ($pgbin)"
    elif [[ $WITH_PG -eq 1 ]]; then echo "  MISSING  postgresql server (initdb, pg_ctl)"; ok=0
    else echo "  -        postgresql server not installed (only needed for scripts/run.sh --mode host)"; fi
    if [[ -x "$VENV/bin/ansible-playbook" ]]; then
        echo "  ok       $("$VENV/bin/ansible-playbook" --version | head -1) (in .venv)"
    elif have ansible-playbook; then
        echo "  ok       $(ansible-playbook --version | head -1) (in PATH)"
    else
        echo "  MISSING  ansible-playbook – run without --no-python"; ok=0
    fi
    if [[ $ok -eq 1 ]]; then
        step "All dependencies present – next: scripts/run.sh"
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
