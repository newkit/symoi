#!/usr/bin/env python3
"""SymoAI: Apache httpd / nginx status, configuration test and TLS certificates.

Prints {"servers": [{"software", "installed", "version", "running", "enabled",
        "config_ok", "config_error", "listen", "vhosts", "certificates"}]}.
Listening ports and virtual hosts come from the configuration (works without
root); the configuration test needs root on most systems (sudo/become).
"""
import datetime
import json
import os
import re
import shutil
import subprocess

TIMEOUT = 60
SEARCH = os.environ.get("PATH", "").split(os.pathsep) + ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/sbin", "/usr/bin"]


def which(*names):
    for n in names:
        for d in SEARCH:
            p = os.path.join(d, n)
            if d and os.path.isfile(p) and os.access(p, os.X_OK):
                return p
    return None


def run(args):
    try:
        p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)
        return p.returncode, p.stdout, p.stderr
    except (OSError, subprocess.SubprocessError) as e:
        return 127, "", str(e)


def running(*process_names):
    rc, out, _ = run(["ps", "-eo", "comm="]) if os.path.exists("/proc") else run(["ps", "-axo", "comm="])
    names = {l.strip().split("/")[-1] for l in out.splitlines()}
    return any(n in names for n in process_names)


def enabled(*units):
    if not which("systemctl"):
        return None
    for u in units:
        rc, out, _ = run(["systemctl", "is-enabled", u])
        state = out.strip()
        if state in ("enabled", "enabled-runtime", "static", "alias"):
            return True
        if state in ("disabled", "masked"):
            return False
    return None


def config_result(rc, out, err):
    text = (err + "\n" + out).strip()
    if rc == 0:
        return True, None
    if "permission denied" in text.lower():
        return None, "configuration test needs sudo/become (permission denied)"
    lines = [l for l in text.splitlines() if l.strip()]
    return False, "\n".join(lines[-3:])[:500] or "configuration test failed"


def certificates(paths):
    res = []
    openssl = which("openssl")
    for path in sorted(set(paths)):
        c = {"path": path, "subject": None, "not_after": None, "days_left": None, "error": None}
        if not openssl:
            c["error"] = "openssl not installed"
        elif not os.path.exists(path):
            c["error"] = "file not found"
        else:
            rc, out, err = run([openssl, "x509", "-in", path, "-noout", "-enddate", "-subject"])
            m = re.search(r"notAfter=(.+)", out)
            if rc != 0 or not m:
                c["error"] = (err.strip().splitlines() or ["cannot read certificate"])[-1][:200]
            else:
                end = datetime.datetime.strptime(m.group(1).strip().replace("  ", " "), "%b %d %H:%M:%S %Y %Z")
                c["not_after"] = end.strftime("%Y-%m-%dT%H:%M:%SZ")
                c["days_left"] = (end - datetime.datetime.utcnow()).days
                s = re.search(r"subject=\s*(.+)", out)
                if s:
                    cn = re.search(r"CN\s*=\s*([^,/]+)", s.group(1))
                    c["subject"] = (cn.group(1) if cn else s.group(1)).strip()
        res.append(c)
    return res


def nginx():
    srv = {"software": "nginx", "installed": False, "version": None, "running": False, "enabled": None,
           "config_ok": None, "config_error": None, "listen": [], "vhosts": [], "certificates": []}
    bin_ = which("nginx")
    if not bin_:
        return srv
    srv["installed"] = True
    rc, out, err = run([bin_, "-v"])
    m = re.search(r"nginx/(\S+)", err + out)
    srv["version"] = m.group(1) if m else None
    srv["running"] = running("nginx")
    srv["enabled"] = enabled("nginx")
    srv["config_ok"], srv["config_error"] = config_result(*run([bin_, "-t"]))
    rc, conf, _ = run([bin_, "-T"])
    if rc == 0:
        conf = "\n".join(l.split("#", 1)[0] for l in conf.splitlines())
        srv["listen"] = sorted({m.group(1).strip() for m in re.finditer(r"^\s*listen\s+([^;]+);", conf, re.M)})
        names = set()
        for m in re.finditer(r"^\s*server_name\s+([^;]+);", conf, re.M):
            names.update(n for n in m.group(1).split() if n not in ("_", '""'))
        srv["vhosts"] = sorted(names)
        srv["certificates"] = certificates(m.group(1).strip().strip('"') for m in re.finditer(r"^\s*ssl_certificate\s+([^;]+);", conf, re.M)
                                           if not m.group(1).strip().startswith("data:"))
    return srv


def apache_files(ctl):
    """Configuration files in use (apachectl -t -D DUMP_INCLUDES), fallback: all *.conf"""
    rc, out, err = run([ctl, "-t", "-D", "DUMP_INCLUDES"])
    # "  (*) /etc/apache2/apache2.conf" and "    (146) /etc/apache2/ports.conf"
    files = re.findall(r"^\s*\((?:\*|\d+)\)\s+(/\S+)", out, re.M)
    if not files:
        for root in ("/etc/apache2", "/etc/httpd", "/usr/local/etc/apache24"):
            for r, _, fs in os.walk(root):
                files += [os.path.join(r, f) for f in fs if f.endswith(".conf")]
    return files


def apache():
    srv = {"software": "apache", "installed": False, "version": None, "running": False, "enabled": None,
           "config_ok": None, "config_error": None, "listen": [], "vhosts": [], "certificates": []}
    ctl = which("apache2ctl", "apachectl")
    bin_ = which("apache2", "httpd")
    if not (ctl or bin_):
        return srv
    srv["installed"] = True
    tool = ctl or bin_
    rc, out, err = run([tool, "-v"])
    m = re.search(r"Apache/(\S+)", out + err)
    srv["version"] = m.group(1) if m else None
    srv["running"] = running("apache2", "httpd")
    srv["enabled"] = enabled("apache2", "httpd")
    srv["config_ok"], srv["config_error"] = config_result(*run([tool, "-t"]))
    rc, out, err = run([tool, "-S"])
    # "port 80 namevhost example.org (file:1)", "default server x (file:1)" and,
    # for a single vhost on an address, "*:8081   example.org (file:1)"
    names = set(re.findall(r"(?:namevhost|server)\s+(\S+)\s+\(", out + err))
    names.update(re.findall(r"(?m)^\S+:\d+\s+(\S+)\s+\(/", out + err))
    srv["vhosts"] = sorted(n for n in names if n not in ("default",))
    listen, certs = set(), []
    for f in apache_files(tool):
        try:
            with open(f, errors="replace") as fh:
                for line in fh:
                    line = line.split("#", 1)[0].strip()
                    m = re.match(r"(?i)^Listen\s+(\S+)", line)
                    if m:
                        listen.add(m.group(1))
                    m = re.match(r"(?i)^SSLCertificateFile\s+\"?([^\"\s]+)", line)
                    if m:
                        certs.append(m.group(1))
        except OSError:
            pass
    srv["listen"] = sorted(listen)
    srv["certificates"] = certificates(certs)
    return srv


if __name__ == "__main__":
    print(json.dumps({"servers": [s for s in (apache(), nginx()) if s["installed"]]}))
