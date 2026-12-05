#!/usr/bin/env python3
"""snmpd "pass" handler of the disposable test target: serves a small fake
switch forwarding table (BRIDGE-MIB / Q-BRIDGE-MIB under .1.3.6.1.2.1.17), so
the MAC table task can be tested against a real SNMP agent. Test environment
only – not part of any task.

  bridge port 1 -> ifIndex 1 (lo), bridge port 2 -> ifIndex 9999 (no ifName)
  VLAN 10 -> FDB 10, VLAN 20 -> FDB 20
  02:00:00:00:00:01 VLAN 10 port 1 learned, 02:00:00:00:00:02 VLAN 10 port 2,
  02:00:00:00:00:03 VLAN 20 port 2, 02:00:5e:00:00:ff VLAN 10 self (own MAC)
"""
import sys

BASE = "1.3.6.1.2.1.17"
FDB = [  # fdb id, mac, bridge port, status (3 learned, 4 self)
    (10, "02:00:00:00:00:01", 1, 3),
    (10, "02:00:00:00:00:02", 2, 3),
    (20, "02:00:00:00:00:03", 2, 3),
    (10, "02:00:5e:00:00:ff", 0, 4),
]
DATA = {}
for bp, ifindex in ((1, 1), (2, 9999)):
    DATA[f"{BASE}.1.4.1.2.{bp}"] = ifindex  # dot1dBasePortIfIndex
for vlan in (10, 20):
    DATA[f"{BASE}.7.1.4.2.1.3.0.{vlan}"] = vlan  # dot1qVlanFdbId (timeMark 0)
for fdb, mac, port, status in FDB:
    idx = ".".join(str(int(o, 16)) for o in mac.split(":"))
    DATA[f"{BASE}.7.1.2.2.1.2.{fdb}.{idx}"] = port  # dot1qTpFdbPort
    DATA[f"{BASE}.7.1.2.2.1.3.{fdb}.{idx}"] = status  # dot1qTpFdbStatus


def key(oid):
    return tuple(int(x) for x in oid.strip(".").split(".") if x)


ORDER = sorted(DATA, key=key)


def reply(oid):
    print("." + oid)
    print("integer")
    print(DATA[oid])


def main():
    if len(sys.argv) < 3:
        return
    mode, oid = sys.argv[1], sys.argv[2].strip(".")
    if mode == "-g" and oid in DATA:
        reply(oid)
    elif mode == "-n":
        for o in ORDER:
            if key(o) > key(oid):
                reply(o)
                break


main()
