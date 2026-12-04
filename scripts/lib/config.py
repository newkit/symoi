#!/usr/bin/env python3
"""Read config.yaml and expose it to shell scripts, compose and the Makefile.

Usage:
  config.py shell [FILE]      print shell code that sets/exports the variables
                              (existing environment variables win)
  config.py get KEY [FILE]    print one value, e.g. "database.port"
  config.py check [FILE]      validate the file, exit 1 on errors

Uses PyYAML when available; otherwise a small built-in parser for the subset
used by config.example.yaml (nested mappings, scalars, comments), so the
scripts work before the Python dependencies are installed.
"""

from __future__ import annotations

import os
import re
import shlex
import sys
from urllib.parse import quote

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFAULT_FILE = os.path.join(ROOT, "config.yaml")

# key -> (default, type)
SCHEMA: dict[str, tuple[object, type]] = {
    "database.host": ("127.0.0.1", str),
    "database.port": (55433, int),
    "database.name": ("symoi", str),
    "database.user": ("symo", str),
    "database.password": ("symo", str),
    "database.url": ("", str),
    "backend.bind_address": ("127.0.0.1", str),
    "backend.port": (8080, int),
    "backend.max_concurrent_runs": (8, int),
    "backend.run_timeout_seconds": (300, int),
    "backend.host_key_checking": (False, bool),
    "backend.custom_playbooks": (True, bool),
    "backend.cookie_secure": (False, bool),
    "backend.log_level": ("info", str),
    "frontend.bind_address": ("127.0.0.1", str),
    "frontend.dev_port": (5173, int),
    "frontend.allowed_hosts": ("", str),
    "containers.project": ("symoi", str),
    "containers.bind_address": ("127.0.0.1", str),
    "containers.ui_port": (8080, int),
    "containers.api_port": (8081, int),
    "paths.run_dir": (".run", str),
    "testing.database_url": ("", str),
    "testing.target_port": (2222, int),
}

PORT_KEYS = [k for k in SCHEMA if k.endswith("port") or k.endswith("_port")]


# --------------------------------------------------------------------- parsing
def _scalar(raw: str) -> object:
    v = raw.strip()
    if v == "" or v in ("~", "null"):
        return ""
    if (v[0] == v[-1]) and v[0] in "\"'" and len(v) >= 2:
        inner = v[1:-1]
        return inner.replace("\\\"", "\"").replace("\\\\", "\\") if v[0] == '"' else inner.replace("''", "'")
    low = v.lower()
    if low in ("true", "yes", "on"):
        return True
    if low in ("false", "no", "off"):
        return False
    if re.fullmatch(r"[-+]?\d+", v):
        return int(v)
    return v


def _strip_comment(line: str) -> str:
    out, quote_ch = [], None
    for i, c in enumerate(line):
        if quote_ch:
            if c == quote_ch:
                quote_ch = None
        elif c in "\"'":
            quote_ch = c
        elif c == "#" and (i == 0 or line[i - 1] in " \t"):
            break
        out.append(c)
    return "".join(out).rstrip()


def parse_minimal(text: str) -> dict:
    """Nested mappings of scalars, indentation based (no lists, no anchors)."""
    root: dict = {}
    stack: list[tuple[int, dict]] = [(-1, root)]
    for n, raw in enumerate(text.splitlines(), 1):
        line = _strip_comment(raw)
        if not line.strip():
            continue
        if "\t" in line[: len(line) - len(line.lstrip())]:
            raise ValueError(f"line {n}: tabs are not allowed for indentation")
        indent = len(line) - len(line.lstrip(" "))
        m = re.fullmatch(r"\s*([A-Za-z0-9_.-]+)\s*:(.*)", line)
        if not m:
            raise ValueError(f"line {n}: expected 'key: value'")
        key, rest = m.group(1), m.group(2)
        while stack and indent <= stack[-1][0]:
            stack.pop()
        if not stack:
            raise ValueError(f"line {n}: bad indentation")
        parent = stack[-1][1]
        if rest.strip() == "":
            child: dict = {}
            parent[key] = child
            stack.append((indent, child))
        else:
            parent[key] = _scalar(rest)
    return root


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as f:
        text = f.read()
    if os.environ.get("SYMO_CONFIG_NO_PYYAML") != "1":
        try:
            import yaml  # type: ignore

            data = yaml.safe_load(text) or {}
            if not isinstance(data, dict):
                raise ValueError("top level must be a mapping")
            return data
        except ImportError:
            pass
    return parse_minimal(text)


# ------------------------------------------------------------------ resolution
def flatten(d: dict, prefix: str = "") -> dict[str, object]:
    out: dict[str, object] = {}
    for k, v in d.items():
        key = f"{prefix}{k}"
        if isinstance(v, dict):
            out.update(flatten(v, key + "."))
        else:
            out[key] = "" if v is None else v
    return out


def resolve(path: str) -> tuple[dict[str, object], list[str]]:
    """Values for all schema keys (defaults filled in) and a list of problems."""
    problems: list[str] = []
    flat = flatten(load(path)) if os.path.exists(path) else {}
    for k in flat:
        if k not in SCHEMA:
            problems.append(f"unknown setting '{k}' (ignored)")
    values: dict[str, object] = {}
    for key, (default, typ) in SCHEMA.items():
        v = flat.get(key, default)
        if typ is int:
            if isinstance(v, bool) or not isinstance(v, int):
                try:
                    v = int(str(v))
                except ValueError:
                    problems.append(f"{key}: expected a number, got {v!r}")
                    v = default
        elif typ is bool:
            if not isinstance(v, bool):
                problems.append(f"{key}: expected true/false, got {v!r}")
                v = default
        else:
            v = "" if v is None else str(v)
        values[key] = v
    for key in PORT_KEYS:
        if not 1 <= int(values[key]) <= 65535:  # type: ignore[arg-type]
            problems.append(f"{key}: port must be between 1 and 65535")
    return values, problems


# environment variables that override single settings (same meaning as the key)
ENV_OVERRIDES: dict[str, str] = {
    "SYMO_DB_HOST": "database.host",
    "SYMO_DB_PORT": "database.port",
    "SYMO_DB_NAME": "database.name",
    "SYMO_DB_USER": "database.user",
    "SYMO_DB_PASSWORD": "database.password",
    "DATABASE_URL": "database.url",
    "SYMO_BACKEND_HOST": "backend.bind_address",
    "SYMO_BACKEND_PORT": "backend.port",
    "MAX_CONCURRENT_RUNS": "backend.max_concurrent_runs",
    "RUN_TIMEOUT_SECS": "backend.run_timeout_seconds",
    "SYMO_HOST_KEY_CHECKING": "backend.host_key_checking",
    "SYMO_CUSTOM_PLAYBOOKS": "backend.custom_playbooks",
    "SYMO_COOKIE_SECURE": "backend.cookie_secure",
    "RUST_LOG": "backend.log_level",
    "SYMO_FRONTEND_HOST": "frontend.bind_address",
    "SYMO_FRONTEND_PORT": "frontend.dev_port",
    "SYMO_FRONTEND_ALLOWED_HOSTS": "frontend.allowed_hosts",
    "SYMO_PROJECT": "containers.project",
    "SYMO_CONTAINERS_HOST": "containers.bind_address",
    "SYMO_UI_PORT": "containers.ui_port",
    "SYMO_API_PORT": "containers.api_port",
    "SYMO_RUN_DIR": "paths.run_dir",
    "TEST_DATABASE_URL": "testing.database_url",
    "SYMO_TARGET_PORT": "testing.target_port",
}


def apply_env(values: dict[str, object], env: dict[str, str]) -> list[str]:
    """Override settings from the environment (non-empty variables only)."""
    problems: list[str] = []
    for name, key in ENV_OVERRIDES.items():
        raw = env.get(name)
        if raw is None or raw == "":
            continue
        typ = SCHEMA[key][1]
        if typ is int:
            try:
                values[key] = int(raw)
            except ValueError:
                problems.append(f"{name}: expected a number, got {raw!r} (ignored)")
        elif typ is bool:
            values[key] = raw.lower() in ("1", "true", "yes", "on")
        else:
            values[key] = raw
    return problems


def env_vars(v: dict[str, object]) -> dict[str, str]:
    """Environment variables consumed by the scripts, compose files and backend."""
    user, pw, name = str(v["database.user"]), str(v["database.password"]), str(v["database.name"])
    creds = f"{quote(user, safe='')}:{quote(pw, safe='')}"
    external = str(v["database.url"])
    local_url = f"postgres://{creds}@{v['database.host']}:{v['database.port']}/{quote(name, safe='')}"
    run_dir = str(v["paths.run_dir"])
    if not os.path.isabs(run_dir):
        run_dir = os.path.join(ROOT, run_dir)
    return {
        "SYMO_DB_HOST": str(v["database.host"]),
        "SYMO_DB_PORT": str(v["database.port"]),
        "SYMO_DB_NAME": name,
        "SYMO_DB_USER": user,
        "SYMO_DB_PASSWORD": pw,
        # URL the backend uses (external server if configured)
        "DATABASE_URL": external or local_url,
        "SYMO_DB_EXTERNAL": "1" if external else "0",
        # URL of the db service as seen from the backend container
        "SYMO_DB_URL_CONTAINER": f"postgres://{creds}@db:5432/{quote(name, safe='')}",
        "SYMO_BACKEND_HOST": str(v["backend.bind_address"]),
        "SYMO_BACKEND_PORT": str(v["backend.port"]),
        "MAX_CONCURRENT_RUNS": str(v["backend.max_concurrent_runs"]),
        "RUN_TIMEOUT_SECS": str(v["backend.run_timeout_seconds"]),
        "SYMO_HOST_KEY_CHECKING": "true" if v["backend.host_key_checking"] else "false",
        "SYMO_CUSTOM_PLAYBOOKS": "true" if v["backend.custom_playbooks"] else "false",
        "SYMO_COOKIE_SECURE": "true" if v["backend.cookie_secure"] else "false",
        "RUST_LOG": str(v["backend.log_level"]),
        "SYMO_FRONTEND_HOST": str(v["frontend.bind_address"]),
        "SYMO_FRONTEND_PORT": str(v["frontend.dev_port"]),
        "SYMO_FRONTEND_ALLOWED_HOSTS": str(v["frontend.allowed_hosts"]),
        "SYMO_PROJECT": str(v["containers.project"]),
        "SYMO_CONTAINERS_HOST": str(v["containers.bind_address"]),
        "SYMO_UI_PORT": str(v["containers.ui_port"]),
        "SYMO_API_PORT": str(v["containers.api_port"]),
        "SYMO_RUN_DIR": run_dir,
        "TEST_DATABASE_URL": str(v["testing.database_url"]),
        "SYMO_TARGET_PORT": str(v["testing.target_port"]),
    }


def main(argv: list[str]) -> int:
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__.strip())
        return 0
    cmd = argv[0]
    try:
        if cmd == "get":
            if len(argv) < 2:
                print("usage: config.py get KEY [FILE]", file=sys.stderr)
                return 2
            key, path = argv[1], argv[2] if len(argv) > 2 else os.environ.get("SYMO_CONFIG", DEFAULT_FILE)
            if key not in SCHEMA:
                print(f"unknown key '{key}'", file=sys.stderr)
                return 2
            values, _ = resolve(path)
            apply_env(values, dict(os.environ))
            val = values[key]
            print(("true" if val else "false") if isinstance(val, bool) else val)
            return 0
        path = argv[1] if len(argv) > 1 else os.environ.get("SYMO_CONFIG", DEFAULT_FILE)
        values, problems = resolve(path)
    except (OSError, ValueError) as e:
        print(f"error: cannot read {path if 'path' in dir() else 'config'}: {e}", file=sys.stderr)
        return 1
    if cmd == "check":
        for p in problems:
            print(f"config: {p}", file=sys.stderr)
        return 1 if any("expected" in p or "must be" in p for p in problems) else 0
    if cmd == "shell":
        # environment variables take precedence over the file; derived values
        # (database URLs, …) are computed from the merged settings
        problems += apply_env(values, dict(os.environ))
        for p in problems:
            print(f"echo {shlex.quote('config warning: ' + p)} >&2")
        for name, val in env_vars(values).items():
            print(f"export {name}={shlex.quote(val)}")
        return 0
    print(f"unknown command '{cmd}'", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
