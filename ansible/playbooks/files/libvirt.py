#!/usr/bin/env python3
"""SymoAI: libvirt virtual machines, storage pools and networks via virsh.

Runs on the monitored server (Python >= 3.6, standard library only).
Usage: libvirt.py [URI]   (default qemu:///system; test:///default = libvirt's mock driver)
Prints one JSON object:
  {"available", "uri", "version", "error", "domains": [...], "pools": [...], "networks": [...]}
qemu:///system needs root (sudo/become) or membership in the libvirt group.
"""
import json
import re
import shutil
import subprocess
import sys

TIMEOUT = 60


def virsh(uri, *args):
    p = subprocess.run(["virsh", "-c", uri] + list(args), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       timeout=TIMEOUT, universal_newlines=True)
    if p.returncode != 0:
        msg = (p.stderr or p.stdout).strip()
        raise RuntimeError(msg.splitlines()[-1] if msg else "virsh exit code %d" % p.returncode)
    return p.stdout


def names(text):
    return [l.strip() for l in text.splitlines() if l.strip()]


def kv(text):
    out = {}
    for line in text.splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            out[k.strip().lower()] = v.strip()
    return out


def num(value):
    m = re.match(r"^\s*(\d+)", value or "")
    return int(m.group(1)) if m else None


def yes(value):
    return (value or "").strip().lower() in ("yes", "enable", "enabled", "true")


def collect(uri):
    info = {"available": False, "uri": uri, "version": None, "error": None, "domains": [], "pools": [], "networks": []}
    if not shutil.which("virsh"):
        return info
    info["available"] = True
    try:
        v = virsh(uri, "version")
        m = re.search(r"Using library: libvirt ([\w.]+)", v)
        info["version"] = m.group(1) if m else None
        doms = names(virsh(uri, "list", "--all", "--name"))
    except Exception as e:  # not reachable, permission denied, ...
        info["error"] = str(e)[:500]
        return info

    for name in doms:
        d = {"name": name, "state": "unknown", "vcpus": None, "max_memory_kb": None, "used_memory_kb": None,
             "autostart": None, "persistent": None}
        try:
            i = kv(virsh(uri, "dominfo", name))
            d.update({
                "state": i.get("state", "unknown"),
                "vcpus": num(i.get("cpu(s)")),
                "max_memory_kb": num(i.get("max memory")),
                "used_memory_kb": num(i.get("used memory")),
                "autostart": yes(i.get("autostart")) if "autostart" in i else None,
                "persistent": yes(i.get("persistent")) if "persistent" in i else None,
            })
        except Exception as e:
            d["state"] = "error: %s" % str(e)[:200]
        info["domains"].append(d)

    try:
        for name in names(virsh(uri, "pool-list", "--all", "--name")):
            p = {"name": name, "state": "unknown", "autostart": None, "capacity_bytes": None,
                 "allocation_bytes": None, "available_bytes": None}
            try:
                i = kv(virsh(uri, "pool-info", "--bytes", name))
                p.update({
                    "state": i.get("state", "unknown"),
                    "autostart": yes(i.get("autostart")) if "autostart" in i else None,
                    "capacity_bytes": num(i.get("capacity")),
                    "allocation_bytes": num(i.get("allocation")),
                    "available_bytes": num(i.get("available")),
                })
            except Exception:
                pass
            info["pools"].append(p)
    except Exception:
        pass

    try:
        for name in names(virsh(uri, "net-list", "--all", "--name")):
            n = {"name": name, "active": False, "autostart": False, "bridge": None}
            try:
                i = kv(virsh(uri, "net-info", name))
                n.update({"active": yes(i.get("active")), "autostart": yes(i.get("autostart")),
                          "bridge": i.get("bridge") or None})
            except Exception:
                pass
            info["networks"].append(n)
    except Exception:
        pass
    return info


if __name__ == "__main__":
    print(json.dumps(collect(sys.argv[1] if len(sys.argv) > 1 else "qemu:///system")))
