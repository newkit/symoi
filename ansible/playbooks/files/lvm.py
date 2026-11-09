#!/usr/bin/env python3
"""Symoi: LVM volume groups, physical and logical volumes (needs root).

Prints {"available", "version", "error", "vgs": [...], "pvs": [...], "lvs": [...]}.
Uses the classic column output (--noheadings --separator) so that old lvm2
versions without JSON reports work too. Sizes are bytes.
"""
import json
import os
import re
import subprocess

TIMEOUT = 120
SEP = "|"
SEARCH = os.environ.get("PATH", "").split(os.pathsep) + ["/usr/local/sbin", "/usr/sbin", "/sbin", "/usr/bin", "/bin"]


def which(name):
    for d in SEARCH:
        p = os.path.join(d, name)
        if d and os.path.isfile(p) and os.access(p, os.X_OK):
            return p
    return None


def report(tool, fields):
    """Rows of an lvm report command as dicts (missing fields: None)."""
    args = [tool, "--noheadings", "--nosuffix", "--units", "b", "--separator", SEP, "-o", ",".join(fields)]
    p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)
    if p.returncode != 0:
        msg = (p.stderr or p.stdout).strip().splitlines()
        raise RuntimeError("%s: %s" % (os.path.basename(tool), msg[-1] if msg else "exit code %d" % p.returncode))
    rows = []
    for line in p.stdout.splitlines():
        if not line.strip():
            continue
        vals = [v.strip() for v in line.strip().split(SEP)]
        rows.append({f: (vals[i] if i < len(vals) and vals[i] != "" else None) for i, f in enumerate(fields)})
    return rows


def num(v):
    try:
        return int(float(v))
    except (TypeError, ValueError):
        return None


def pct(v):
    try:
        return round(float(v), 2)
    except (TypeError, ValueError):
        return None


def attr(a, i):
    return a[i] if a and len(a) > i and a[i] != "-" else ""


# lv_attr: (1) volume type, (5) state, (9) health – see lvs(8)
LV_TYPES = {"C": "cache", "m": "mirrored", "M": "mirrored", "o": "origin", "O": "origin", "r": "raid", "R": "raid",
            "s": "snapshot", "S": "snapshot", "p": "pvmove", "v": "virtual", "i": "image", "I": "image", "l": "log",
            "c": "conversion", "V": "thin", "t": "thin-pool", "T": "thin-pool-data", "e": "metadata", "d": "vdo-pool", "D": "vdo-pool-data"}
LV_STATES = {"a": "active", "s": "suspended", "I": "invalid snapshot", "S": "invalid suspended snapshot",
             "m": "snapshot merge failed", "M": "suspended snapshot merge failed", "d": "mapped device present without tables",
             "i": "mapped device present with inactive table", "h": "historical", "c": "check needed", "X": "unknown"}
LV_HEALTH = {"p": "partial", "r": "refresh needed", "m": "mismatches exist", "w": "writemostly", "X": "unknown",
             "M": "metadata read only", "R": "needs repair", "F": "failed", "D": "data space out", "E": "dm-writecache error"}


def main():
    out = {"available": False, "version": None, "error": None, "vgs": [], "pvs": [], "lvs": []}
    tools = {t: which(t) for t in ("vgs", "pvs", "lvs")}
    if not all(tools.values()):
        print(json.dumps(out))
        return
    out["available"] = True
    try:
        p = subprocess.run([which("lvm") or tools["lvs"], "version"], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                           universal_newlines=True, timeout=TIMEOUT)
        m = re.search(r"LVM version:\s*(\S+)", p.stdout)
        out["version"] = m.group(1) if m else None
    except (OSError, subprocess.SubprocessError):
        pass
    try:
        for r in report(tools["vgs"], ["vg_name", "vg_size", "vg_free", "pv_count", "lv_count", "snap_count", "vg_attr"]):
            a = r["vg_attr"] or ""
            out["vgs"].append({"name": r["vg_name"], "size_bytes": num(r["vg_size"]), "free_bytes": num(r["vg_free"]),
                               "pv_count": num(r["pv_count"]) or 0, "lv_count": num(r["lv_count"]) or 0,
                               "snap_count": num(r["snap_count"]) or 0,
                               "partial": attr(a, 3) == "p", "exported": attr(a, 2) == "x", "attr": a})
        for r in report(tools["pvs"], ["pv_name", "vg_name", "pv_size", "pv_free", "pv_attr"]):
            a = r["pv_attr"] or ""
            out["pvs"].append({"name": r["pv_name"], "vg": r["vg_name"] or "", "size_bytes": num(r["pv_size"]),
                               "free_bytes": num(r["pv_free"]), "missing": attr(a, 2) == "m", "attr": a})
        fields = ["vg_name", "lv_name", "lv_size", "lv_attr", "segtype", "data_percent", "metadata_percent", "pool_lv", "origin"]
        for r in report(tools["lvs"], fields):
            a = r["lv_attr"] or ""
            out["lvs"].append({
                "vg": r["vg_name"], "name": r["lv_name"], "size_bytes": num(r["lv_size"]),
                "type": LV_TYPES.get(attr(a, 0), "linear" if (r["segtype"] or "") in ("linear", "striped", "") else r["segtype"]),
                "segtype": r["segtype"] or "",
                "active": attr(a, 4) == "a",
                "state": LV_STATES.get(attr(a, 4), "inactive" if not attr(a, 4) else attr(a, 4)),
                "health": LV_HEALTH.get(attr(a, 8)) if attr(a, 8) else None,
                "data_percent": pct(r["data_percent"]), "metadata_percent": pct(r["metadata_percent"]),
                "pool": r["pool_lv"] or None, "origin": r["origin"] or None, "attr": a,
            })
    except Exception as e:  # not root, lvmetad/locking problems, ...
        out["error"] = str(e)[:500]
    print(json.dumps(out))


if __name__ == "__main__":
    main()
