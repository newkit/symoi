#!/usr/bin/env python3
"""Symoi: LXC system containers – classic LXC (lxc-ls/lxc-info), LXD (lxc)
and Incus (incus).

Prints {"managers": [{"manager", "available", "version", "error", "containers": [...]}]}
with containers {name, type, state, autostart, ipv4, memory_bytes, cpu_seconds, pid}.
Classic LXC and the LXD/Incus daemons usually need root (sudo/become).
"""
import json
import os
import re
import subprocess

TIMEOUT = 120
SEARCH = os.environ.get("PATH", "").split(os.pathsep) + ["/snap/bin", "/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/sbin", "/usr/bin", "/bin"]


def which(name):
    for d in SEARCH:
        p = os.path.join(d, name)
        if d and os.path.isfile(p) and os.access(p, os.X_OK):
            return p
    return None


def run(args):
    p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)
    if p.returncode != 0:
        msg = (p.stderr or p.stdout).strip().splitlines()
        raise RuntimeError("%s: %s" % (os.path.basename(args[0]), msg[-1] if msg else "exit code %d" % p.returncode))
    return p.stdout


def classic(tool):
    mgr = {"manager": "lxc", "available": True, "version": None, "error": None, "containers": []}
    try:
        mgr["version"] = run([tool, "--version"]).strip() or None
        # IPV4 last: it is a comma separated list that may contain spaces
        for line in run([tool, "--fancy", "--fancy-format", "NAME,STATE,AUTOSTART,IPV4"]).splitlines()[1:]:
            f = line.split(None, 3)
            if len(f) < 3:
                continue
            ipv4 = [] if len(f) < 4 or f[3].strip() == "-" else [x.strip() for x in f[3].split(",") if x.strip()]
            c = {"name": f[0], "type": "container", "state": f[1].lower(), "autostart": f[2] in ("1", "YES", "yes", "true"),
                 "ipv4": ipv4, "memory_bytes": None, "cpu_seconds": None, "pid": None}
            info = which("lxc-info")
            if info and c["state"] == "running":
                try:
                    # -H: raw values – memory in bytes, CPU time in nanoseconds
                    txt = run([info, "-n", c["name"], "-H"])
                    m = re.search(r"^Memory use:\s*(\d+)", txt, re.M)
                    c["memory_bytes"] = int(m.group(1)) if m else None
                    m = re.search(r"^CPU use:\s*(\d+)", txt, re.M)
                    c["cpu_seconds"] = round(int(m.group(1)) / 1e9, 1) if m else None
                    m = re.search(r"^PID:\s*(\d+)", txt, re.M)
                    c["pid"] = int(m.group(1)) if m else None
                except Exception:
                    pass
            mgr["containers"].append(c)
    except Exception as e:
        mgr["error"] = str(e)[:500]
    return mgr


def daemon(name, tool):
    """LXD ('lxc' client) or Incus: list --format json includes state."""
    mgr = {"manager": name, "available": True, "version": None, "error": None, "containers": []}
    try:
        v = run([tool, "version"]).strip().splitlines()
        mgr["version"] = (v[-1].split(":", 1)[-1].strip() if v else None) or None
        for i in json.loads(run([tool, "list", "--format", "json"])):
            st = i.get("state") or {}
            ipv4 = []
            for nic, net in (st.get("network") or {}).items():
                if nic == "lo":
                    continue
                ipv4 += [a["address"] for a in net.get("addresses", []) if a.get("family") == "inet" and a.get("scope") == "global"]
            cpu = (st.get("cpu") or {}).get("usage")
            mgr["containers"].append({
                "name": i.get("name", ""),
                "type": "vm" if i.get("type") == "virtual-machine" else "container",
                "state": (i.get("status") or "unknown").lower(),
                "autostart": str((i.get("config") or {}).get("boot.autostart", "")).lower() == "true",
                "ipv4": ipv4,
                "memory_bytes": (st.get("memory") or {}).get("usage") or None,
                "cpu_seconds": cpu / 1e9 if isinstance(cpu, (int, float)) and cpu else None,
                "pid": st.get("pid") or None,
            })
    except Exception as e:
        mgr["error"] = str(e)[:500]
    return mgr


def main():
    managers = []
    tool = which("lxc-ls")
    if tool:
        managers.append(classic(tool))
    # the LXD client is called "lxc" (classic LXC only has lxc-* commands)
    for name, cmd in (("lxd", "lxc"), ("incus", "incus")):
        tool = which(cmd)
        if tool:
            managers.append(daemon(name, tool))
    print(json.dumps({"managers": managers}))


if __name__ == "__main__":
    main()
