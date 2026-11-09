#!/usr/bin/env python3
"""SymoAI: list Docker and Podman containers with state, health and resource use.

Runs on the monitored server (Python >= 3.6, standard library only) and prints
one JSON object:
  {"engines": [{"engine", "available", "version", "error", "containers": [...]}]}
Without root (sudo/become) only the containers visible to the login user are
listed (Docker: needs the docker group; Podman: the user's rootless containers).
"""
import json
import re
import shutil
import subprocess

TIMEOUT = 60
UNITS = {
    "b": 1, "kb": 1000, "mb": 1000 ** 2, "gb": 1000 ** 3, "tb": 1000 ** 4,
    "kib": 1024, "mib": 1024 ** 2, "gib": 1024 ** 3, "tib": 1024 ** 4,
}


def run(args):
    p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=TIMEOUT,
                       universal_newlines=True)
    if p.returncode != 0:
        raise RuntimeError((p.stderr or p.stdout).strip().splitlines()[-1] if (p.stderr or p.stdout).strip()
                           else "exit code %d" % p.returncode)
    return p.stdout


def json_records(text):
    """Docker prints one JSON object per line, Podman a JSON array."""
    text = text.strip()
    if not text:
        return []
    if text.startswith("["):
        return json.loads(text)
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def size(value):
    """'12.3MiB' / '26.5MB' / '512B' -> bytes"""
    m = re.match(r"^\s*([\d.]+)\s*([a-zA-Z]*)\s*$", value or "")
    if not m:
        return None
    unit = (m.group(2) or "b").lower()
    return int(float(m.group(1)) * UNITS[unit]) if unit in UNITS else None


def percent(value):
    try:
        return round(float(str(value).strip().rstrip("%")), 2)
    except ValueError:
        return None


def health_from(status):
    m = re.search(r"\((healthy|unhealthy|health: starting)\)", status or "")
    if not m:
        return None
    return "starting" if m.group(1) == "health: starting" else m.group(1)


def exit_code_from(status):
    m = re.search(r"Exited \((-?\d+)\)", status or "")
    return int(m.group(1)) if m else None


def first(d, *keys):
    for k in keys:
        if k in d and d[k] not in (None, ""):
            return d[k]
    return None


def collect(engine):
    info = {"engine": engine, "available": False, "version": None, "error": None, "containers": []}
    if not shutil.which(engine):
        return info
    info["available"] = True
    try:
        info["version"] = run([engine, "version", "--format", "{{.Client.Version}}"]).strip() or None
    except Exception:
        pass
    try:
        if engine == "docker":
            rows = json_records(run([engine, "ps", "-a", "--no-trunc", "--format", "{{json .}}"]))
        else:
            rows = json_records(run([engine, "ps", "-a", "--format", "json"]))
    except Exception as e:  # daemon not running, permission denied, ...
        info["error"] = str(e)[:500]
        return info

    stats = {}
    try:
        fmt = ["--format", "{{json .}}"] if engine == "docker" else ["--format", "json"]
        for s in json_records(run([engine, "stats", "--no-stream", "--all"] + fmt)):
            name = first(s, "Name", "name")
            mem = (first(s, "MemUsage", "mem_usage") or "").split("/")
            stats[name] = {
                "cpu_percent": percent(first(s, "CPUPerc", "cpu_percent") or ""),
                "mem_usage_bytes": size(mem[0]) if mem and mem[0].strip() else None,
                "mem_limit_bytes": size(mem[1]) if len(mem) > 1 else None,
            }
    except Exception:
        pass  # stats are optional (e.g. rootless without cgroup delegation)

    for r in rows:
        names = first(r, "Names", "Name")
        name = names[0] if isinstance(names, list) else str(names or "").split(",")[0]
        status = str(first(r, "Status") or "")
        state = str(first(r, "State") or "unknown").lower()
        exit_code = r.get("ExitCode") if engine == "podman" and state == "exited" else exit_code_from(status)
        created = first(r, "CreatedAt", "Created")
        s = stats.get(name, {})
        info["containers"].append({
            "id": str(first(r, "ID", "Id") or "")[:12],
            "name": name,
            "image": str(first(r, "Image") or ""),
            "state": state,
            "status": status,
            "health": health_from(status),
            "exit_code": exit_code,
            "created": str(created) if created is not None else None,
            "cpu_percent": s.get("cpu_percent") if state == "running" else None,
            "mem_usage_bytes": s.get("mem_usage_bytes") if state == "running" else None,
            "mem_limit_bytes": s.get("mem_limit_bytes") if state == "running" else None,
        })
    info["containers"].sort(key=lambda c: c["name"])
    return info


if __name__ == "__main__":
    print(json.dumps({"engines": [collect("docker"), collect("podman")]}))
