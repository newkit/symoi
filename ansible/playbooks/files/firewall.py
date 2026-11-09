#!/usr/bin/env python3
"""SymoAI: pfSense / OPNsense status (FreeBSD pf firewall), needs root.

Usage: firewall.py pfsense|opnsense
Prints {"flavor", "available", "version", "pf_enabled", "states_current",
        "states_limit", "rules", "carp": [...], "gateways": [...] | null,
        "services": [...] | null, "errors": [...]}.
Every part is optional: missing commands give null values and a note in
"errors" instead of failing the whole collection.
"""
import json
import os
import re
import shutil
import subprocess
import sys

TIMEOUT = 60
# test hook: read /etc/version etc. below this directory
ROOT = os.environ.get("SYMO_ROOT", "")
SEARCH = os.environ.get("PATH", "").split(os.pathsep) + ["/usr/local/sbin", "/usr/local/bin", "/sbin", "/usr/sbin", "/usr/bin"]


def which(name):
    for d in SEARCH:
        p = os.path.join(d, name)
        if d and os.path.isfile(p) and os.access(p, os.X_OK):
            return p
    return None


def run(args):
    p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)
    if p.returncode != 0:
        msg = (p.stderr or p.stdout).strip()
        raise RuntimeError("%s: %s" % (os.path.basename(args[0]), msg.splitlines()[-1] if msg else "exit code %d" % p.returncode))
    return p.stdout


def read(path):
    try:
        with open(path) as f:
            return f.read().strip()
    except OSError:
        return ""


def num(text):
    m = re.search(r"([\d.]+)", text or "")
    return float(m.group(1)) if m else None


def version(flavor, errors):
    if flavor == "pfsense":
        v = read(ROOT + "/etc/version")
        patch = read(ROOT + "/etc/version.patch")
        return (v + ("-p" + patch if patch and patch != "0" else "")) or None
    tool = which("opnsense-version")
    if not tool:
        return None
    try:
        j = json.loads(run([tool, "-O"]))
        return j.get("product_version") or j.get("CORE_VERSION")
    except Exception:
        try:
            m = re.search(r"OPNsense\s+(\S+)", run([tool]))
            return m.group(1) if m else None
        except Exception as e:
            errors.append(str(e))
            return None


def pf_info(out, errors):
    pfctl = which("pfctl")
    if not pfctl:
        errors.append("pfctl not found")
        return
    try:
        info = run([pfctl, "-si"])
        m = re.search(r"Status:\s*(\w+)", info)
        out["pf_enabled"] = (m.group(1).lower() == "enabled") if m else None
        m = re.search(r"current entries\s+(\d+)", info)
        out["states_current"] = int(m.group(1)) if m else None
    except Exception as e:
        errors.append(str(e))
    try:
        m = re.search(r"^states\s+hard limit\s+(\d+)", run([pfctl, "-sm"]), re.M)
        out["states_limit"] = int(m.group(1)) if m else None
    except Exception as e:
        errors.append(str(e))
    try:
        out["rules"] = len([l for l in run([pfctl, "-sr"]).splitlines() if l.strip()])
    except Exception as e:
        errors.append(str(e))


def carp(errors):
    """ifconfig: 'em0: flags=…' followed by '\tcarp: MASTER vhid 1 advbase 1 advskew 0'"""
    res, iface = [], None
    try:
        for line in run([which("ifconfig") or "ifconfig"]).splitlines():
            m = re.match(r"^(\S+):\s+flags=", line)
            if m:
                iface = m.group(1)
                continue
            m = re.search(r"carp:\s+(\w+)\s+vhid\s+(\d+)", line)
            if m and iface:
                res.append({"interface": iface, "vhid": int(m.group(2)), "state": m.group(1).upper()})
    except Exception as e:
        errors.append(str(e))
    return res


def gateway(name, status, delay=None, loss=None, monitor=None):
    status = (status or "unknown").strip().lower()
    return {"name": name, "monitor": monitor or None, "delay_ms": num(delay), "loss_percent": num(loss),
            # dpinger: "none" means no alarm (= online)
            "status": "online" if status in ("none", "online", "") else status}


def gateways_pfsense(errors):
    tool = which("pfSsh.php")
    if not tool:
        return None
    try:
        lines = [l for l in run([tool, "playback", "gatewaystatus"]).splitlines() if l.strip()]
        head = [h.lower() for h in lines[0].split()] if lines else []
        if "name" not in head or "status" not in head:
            raise RuntimeError("unexpected gatewaystatus output")
        res = []
        for l in lines[1:]:
            f = l.split()
            row = dict(zip(head, f))
            res.append(gateway(row.get("name"), row.get("status"), row.get("delay"), row.get("loss"), row.get("monitor")))
        return res
    except Exception as e:
        errors.append(str(e))
        return None


def gateways_opnsense(errors):
    for args in (["pluginctl", "-r", "return_gateways_status"], ["configctl", "interface", "gateways", "status"]):
        tool = which(args[0])
        if not tool:
            continue
        try:
            data = json.loads(run([tool] + args[1:]))
            items = data.values() if isinstance(data, dict) else data
            return [gateway(g.get("name"), g.get("status"), g.get("delay"), g.get("loss"), g.get("monitorip") or g.get("monitor"))
                    for g in items if isinstance(g, dict)]
        except Exception as e:
            errors.append(str(e))
    return None


PHP_SERVICES = (
    'require_once("config.inc"); require_once("service-utils.inc"); $o = array();'
    ' foreach (get_services() as $s) { $o[] = array("name" => $s["name"], "description" => isset($s["description"]) ? $s["description"] : "",'
    ' "running" => (bool) get_service_status($s)); } echo json_encode($o);'
)


def services_pfsense(errors):
    php = which("php")
    if not php:
        return None
    try:
        return [{"name": s.get("name", ""), "description": s.get("description", ""), "running": bool(s.get("running"))}
                for s in json.loads(run([php, "-r", PHP_SERVICES]))]
    except Exception as e:
        errors.append(str(e))
        return None


def main():
    flavor = (sys.argv[1] if len(sys.argv) > 1 else "pfsense").lower()
    errors = []
    out = {"flavor": flavor, "available": False, "version": None, "pf_enabled": None, "states_current": None,
           "states_limit": None, "rules": None, "carp": [], "gateways": None, "services": None, "errors": errors}
    out["version"] = version(flavor, errors)
    if out["version"] is None:
        print(json.dumps(out))
        return
    out["available"] = True
    pf_info(out, errors)
    out["carp"] = carp(errors)
    if flavor == "pfsense":
        out["gateways"] = gateways_pfsense(errors)
        out["services"] = services_pfsense(errors)
    else:
        out["gateways"] = gateways_opnsense(errors)
    print(json.dumps(out))


if __name__ == "__main__":
    main()
