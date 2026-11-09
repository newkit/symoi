#!/usr/bin/env python3
"""Symoi: detect platform capabilities, uptime and boot id (Linux and BSD).

Prints {"capabilities": [...], "uptime_seconds": n, "boot_id": "..."}.
Capabilities decide which tasks run on a server and which tabs are shown:
  linux | freebsd/openbsd/netbsd + bsd | proxmox | pfsense | opnsense |
  apache | nginx | docker | podman | libvirt | lvm | lxc
"""
import json
import os
import platform
import re
import subprocess
import time

# sbin directories are often not in a normal user's PATH
SEARCH = os.environ.get("PATH", "").split(os.pathsep) + ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/sbin", "/usr/bin", "/bin", "/snap/bin"]
# test hook: read /sys below this directory
ROOT = os.environ.get("SYMO_ROOT", "")


def which(*names):
    for n in names:
        for d in SEARCH:
            p = os.path.join(d, n)
            if d and os.path.isfile(p) and os.access(p, os.X_OK):
                return p
    return None


def read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return ""


def uptime_and_boot(system):
    if system == "linux":
        up = read("/proc/uptime").split()
        return (int(float(up[0])) if up else 0), read("/proc/sys/kernel/random/boot_id").strip()
    # BSD: kern.boottime = "{ sec = 1699999999, usec = 123 } ..."
    try:
        out = subprocess.run(["sysctl", "-n", "kern.boottime"], stdout=subprocess.PIPE, universal_newlines=True, timeout=10).stdout
        m = re.search(r"sec\s*=\s*(\d+)", out) or re.search(r"^(\d+)", out.strip())
        boot = int(m.group(1)) if m else 0
    except (OSError, subprocess.SubprocessError):
        boot = 0
    return (int(time.time()) - boot if boot else 0), (str(boot) if boot else "")


def lvm_in_use():
    """Active logical volumes are device-mapper devices with an "LVM-" uuid
    (readable without root, unlike the LVM metadata)."""
    base = ROOT + "/sys/block"
    try:
        names = os.listdir(base)
    except OSError:
        return False
    return any(n.startswith("dm-") and read(os.path.join(base, n, "dm", "uuid")).startswith("LVM-") for n in names)


def main():
    system = platform.system().lower()
    caps = []
    if system == "linux":
        caps.append("linux")
    elif "bsd" in system:
        caps += [system, "bsd"]
    if os.path.isdir("/etc/pve") or which("pvesh"):
        caps.append("proxmox")
    if "pfsense" in read("/etc/platform").lower() or os.path.exists("/usr/local/sbin/pfSsh.php"):
        caps.append("pfsense")
    if which("opnsense-version"):
        caps.append("opnsense")
    if which("apache2", "httpd", "apachectl"):
        caps.append("apache")
    if which("nginx"):
        caps.append("nginx")
    for tool, cap in (("docker", "docker"), ("podman", "podman"), ("virsh", "libvirt")):
        if which(tool):
            caps.append(cap)
    if which("lvs") and lvm_in_use():
        caps.append("lvm")
    # classic LXC (lxc-*), LXD (client "lxc") or Incus
    if which("lxc-ls", "lxc", "incus"):
        caps.append("lxc")
    uptime, boot_id = uptime_and_boot(system)
    print(json.dumps({"capabilities": caps, "uptime_seconds": uptime, "boot_id": boot_id}))


if __name__ == "__main__":
    main()
