#!/usr/bin/env python3
"""SymoAI: Proxmox VE status via pvesh (run on a PVE node, needs root).

Prints {"available", "error", "version", "node", "cluster_name", "quorate",
        "nodes": [...], "guests": [...], "storages": [...], "backups": [...]}.
"""
import json
import os
import shutil
import subprocess

TIMEOUT = 120


def pvesh(*path_and_args):
    p = subprocess.run(["pvesh", "get"] + list(path_and_args) + ["--output-format", "json"],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)
    if p.returncode != 0:
        msg = (p.stderr or p.stdout).strip()
        raise RuntimeError(msg.splitlines()[-1] if msg else "pvesh exit code %d" % p.returncode)
    return json.loads(p.stdout or "null")


def pct(fraction):
    try:
        return round(float(fraction) * 100, 1)
    except (TypeError, ValueError):
        return None


def main():
    out = {"available": False, "error": None, "version": None, "node": None, "cluster_name": None, "quorate": None,
           "nodes": [], "guests": [], "storages": [], "backups": []}
    if not shutil.which("pvesh"):
        print(json.dumps(out))
        return
    out["available"] = True
    try:
        v = pvesh("/version")
        out["version"] = v.get("version") if isinstance(v, dict) else None
        status = pvesh("/cluster/status") or []
        resources = pvesh("/cluster/resources") or []
    except Exception as e:  # not root, pve-cluster not running, ...
        out["error"] = str(e)[:500]
        print(json.dumps(out))
        return

    for s in status:
        if s.get("type") == "cluster":
            out["cluster_name"] = s.get("name")
            out["quorate"] = bool(s.get("quorate"))
        elif s.get("type") == "node" and s.get("local"):
            out["node"] = s.get("name")
    if not out["node"]:
        out["node"] = os.uname()[1].split(".")[0]

    for r in resources:
        t = r.get("type")
        if t == "node":
            out["nodes"].append({
                "name": r.get("node"), "online": r.get("status") == "online",
                "cpu_percent": pct(r.get("cpu")), "maxcpu": r.get("maxcpu"),
                "mem_bytes": r.get("mem"), "maxmem_bytes": r.get("maxmem"), "uptime_seconds": r.get("uptime"),
            })
        elif t in ("qemu", "lxc"):
            out["guests"].append({
                "vmid": r.get("vmid"), "name": r.get("name") or str(r.get("vmid")), "kind": t, "node": r.get("node"),
                "status": r.get("status", "unknown"), "template": bool(r.get("template")),
                "cpu_percent": pct(r.get("cpu")), "maxcpu": r.get("maxcpu"),
                "mem_bytes": r.get("mem"), "maxmem_bytes": r.get("maxmem"), "uptime_seconds": r.get("uptime"),
            })
        elif t == "storage":
            out["storages"].append({
                "name": r.get("storage"), "node": r.get("node"), "kind": r.get("plugintype"),
                "status": r.get("status", "unknown"), "shared": bool(r.get("shared")),
                "total_bytes": r.get("maxdisk"), "used_bytes": r.get("disk"),
            })
    out["guests"].sort(key=lambda g: (g["vmid"] or 0))

    try:
        tasks = pvesh("/nodes/%s/tasks" % out["node"], "--typefilter", "vzdump", "--limit", "10") or []
        for t in tasks:
            out["backups"].append({
                "starttime": t.get("starttime"), "endtime": t.get("endtime"),
                # finished tasks carry a status: "OK", "job errors", an error text, ...
                "status": t.get("status") or "running", "id": t.get("id") or "",
            })
    except Exception:
        pass
    print(json.dumps(out))


if __name__ == "__main__":
    main()
