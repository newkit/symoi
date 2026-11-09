#!/usr/bin/env python3
"""SymoAI: clear package caches, old journal entries and old temp files.

Usage: cleanup.py PACKAGE_CACHE(0|1) JOURNAL_DAYS TMP_DAYS DRY_RUN(0|1)
  JOURNAL_DAYS / TMP_DAYS = 0 skips that step.
Prints {"dry_run", "freed_bytes", "steps": [{"name", "freed_bytes", "detail"}]}.
Temp files: regular files/symlinks in /tmp and /var/tmp whose modification
AND access time are older than TMP_DAYS; afterwards empty directories of that
age. Never follows symlinks, stays on the same filesystem and skips sockets,
pipes, devices and paths owned by systemd/X11/snap.
"""
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import time

TIMEOUT = 900
SKIP_NAMES = (".X11-unix", ".ICE-unix", ".XIM-unix", ".font-unix", ".Test-unix", "systemd-private-", "snap-private-tmp", ".s.PGSQL")


def run(args):
    return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True, timeout=TIMEOUT)


def du(path):
    total = 0
    for root, dirs, files in os.walk(path, onerror=lambda e: None):
        for f in files:
            try:
                total += os.lstat(os.path.join(root, f)).st_size
            except OSError:
                pass
    return total


def shown(cmd):
    """The command as shown in the result (without the apt lock option)."""
    return [c for c in cmd if c != "-o" and "Lock::Timeout" not in c]


def package_cache(dry):
    if shutil.which("apt-get"):
        # wait for a running apt/unattended-upgrades instead of failing on the lock
        paths, cmd = ["/var/cache/apt/archives"], ["apt-get", "-o", "DPkg::Lock::Timeout=300", "clean"]
    elif shutil.which("dnf"):
        paths, cmd = ["/var/cache/dnf", "/var/cache/libdnf5"], ["dnf", "clean", "all"]
    elif shutil.which("yum"):
        paths, cmd = ["/var/cache/yum"], ["yum", "clean", "all"]
    elif shutil.which("zypper"):
        paths, cmd = ["/var/cache/zypp/packages"], ["zypper", "--non-interactive", "clean", "--all"]
    else:
        return {"name": "package cache", "freed_bytes": 0, "detail": "no supported package manager"}
    before = sum(du(p) for p in paths if os.path.isdir(p))
    if dry:
        return {"name": "package cache", "freed_bytes": before, "detail": "would run: %s" % " ".join(shown(cmd))}
    r = run(cmd)
    cmd = shown(cmd)
    if r.returncode != 0:
        return {"name": "package cache", "freed_bytes": 0, "detail": "%s failed: %s" % (" ".join(cmd), (r.stderr or r.stdout).strip()[-300:])}
    after = sum(du(p) for p in paths if os.path.isdir(p))
    return {"name": "package cache", "freed_bytes": max(0, before - after), "detail": " ".join(cmd)}


def journal_usage():
    r = run(["journalctl", "--disk-usage"])
    m = re.search(r"take up ([\d.]+)\s*([KMGT]?)B?", r.stdout + r.stderr)
    if not m:
        return None
    return int(float(m.group(1)) * {"": 1, "K": 1024, "M": 1024 ** 2, "G": 1024 ** 3, "T": 1024 ** 4}[m.group(2)])


def journal(days, dry):
    if not shutil.which("journalctl"):
        return {"name": "journal", "freed_bytes": 0, "detail": "no systemd journal"}
    before = journal_usage()
    if dry:
        return {"name": "journal", "freed_bytes": 0, "detail": "would run: journalctl --vacuum-time=%dd (journal uses %s bytes)" % (days, before)}
    r = run(["journalctl", "--vacuum-time=%dd" % days])
    if r.returncode != 0:
        return {"name": "journal", "freed_bytes": 0, "detail": "journalctl --vacuum-time failed: %s" % (r.stderr or r.stdout).strip()[-300:]}
    after = journal_usage()
    freed = max(0, before - after) if before is not None and after is not None else 0
    return {"name": "journal", "freed_bytes": freed, "detail": "journalctl --vacuum-time=%dd" % days}


def skipped(name):
    return any(name.startswith(s) for s in SKIP_NAMES)


def temp_files(days, dry):
    cutoff = time.time() - days * 86400
    freed, files, dirs = 0, 0, 0
    for top in ("/tmp", "/var/tmp"):
        try:
            dev = os.lstat(top).st_dev
        except OSError:
            continue
        # bottom-up so emptied directories can be removed afterwards
        for root, dnames, fnames in os.walk(top, topdown=True, onerror=lambda e: None):
            dnames[:] = [d for d in dnames if not skipped(d) and not os.path.islink(os.path.join(root, d))]
            for f in fnames:
                if skipped(f):
                    continue
                p = os.path.join(root, f)
                try:
                    st = os.lstat(p)
                except OSError:
                    continue
                if st.st_dev != dev or not (stat.S_ISREG(st.st_mode) or stat.S_ISLNK(st.st_mode)):
                    continue
                if st.st_mtime < cutoff and st.st_atime < cutoff:
                    if not dry:
                        try:
                            os.unlink(p)
                        except OSError:
                            continue
                    freed += st.st_size
                    files += 1
        for root, dnames, fnames in os.walk(top, topdown=False, onerror=lambda e: None):
            if root == top or skipped(os.path.basename(root)):
                continue
            try:
                st = os.lstat(root)
                if st.st_dev == dev and st.st_mtime < cutoff and not os.listdir(root):
                    if not dry:
                        os.rmdir(root)
                    dirs += 1
            except OSError:
                pass
    verb = "would remove" if dry else "removed"
    return {"name": "temp files", "freed_bytes": freed,
            "detail": "%s %d file(s) and %d empty director%s older than %d days in /tmp and /var/tmp" % (verb, files, dirs, "y" if dirs == 1 else "ies", days)}


def main():
    pkg, jdays, tdays, dry = (int(a) for a in (sys.argv[1:5] + ["1", "30", "10", "0"][len(sys.argv) - 1:]))
    steps = []
    if pkg:
        steps.append(package_cache(dry))
    if jdays > 0:
        steps.append(journal(jdays, dry))
    if tdays > 0:
        steps.append(temp_files(tdays, dry))
    print(json.dumps({"dry_run": bool(dry), "freed_bytes": sum(s["freed_bytes"] for s in steps), "steps": steps}))


if __name__ == "__main__":
    main()
