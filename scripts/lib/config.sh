# shellcheck shell=bash
# Load the SymoAI configuration (config.yaml) into environment variables.
# Source it from a script after ROOT is set:   source "$ROOT/scripts/lib/config.sh"
#
# - creates config.yaml from config.example.yaml on first use
# - environment variables override values from the file (see config.example.yaml)
# - loaded once per process tree (nested scripts reuse the exported values)

if [[ "${SYMO_CONFIG_LOADED:-}" != 1 ]]; then
    SYMO_CONFIG="${SYMO_CONFIG:-$ROOT/config.yaml}"
    if [[ ! -f "$SYMO_CONFIG" ]]; then
        if [[ "$SYMO_CONFIG" == "$ROOT/config.yaml" && -f "$ROOT/config.example.yaml" ]]; then
            cp "$ROOT/config.example.yaml" "$SYMO_CONFIG"
            chmod 600 "$SYMO_CONFIG"
            echo "note: created config.yaml from config.example.yaml – adjust ports and passwords there" >&2
        else
            echo "error: config file $SYMO_CONFIG not found" >&2
            exit 1
        fi
    fi
    command -v python3 >/dev/null 2>&1 || { echo "error: python3 is needed to read $SYMO_CONFIG" >&2; exit 1; }
    _symo_cfg="$(python3 "$ROOT/scripts/lib/config.py" shell "$SYMO_CONFIG")" || { echo "error: invalid $SYMO_CONFIG" >&2; exit 1; }
    eval "$_symo_cfg"
    unset _symo_cfg
    export SYMO_CONFIG SYMO_CONFIG_LOADED=1
fi
