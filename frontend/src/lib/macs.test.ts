import { describe, expect, it } from "vitest";
import type { MacHistoryRow, MacSighting, TracedMac } from "../api/types";
import { filterHistory, macLocation, macTraceLink, macsPerPort, parseMacQuery, portLabel } from "./macs";
import { tabVisible } from "./tabs";

describe("MAC trace query", () => {
  it("accepts MACs in any notation, parts and IPv4 like the backend", () => {
    for (const q of ["AA:BB:CC:00:11:22", "aa-bb-cc-00-11-22", "aabb.cc00.1122", "aabbcc001122", " aa bb cc 00 11 22 "]) {
      expect(parseMacQuery(q)).toEqual({ kind: "mac", value: "aa:bb:cc:00:11:22" });
    }
    expect(parseMacQuery("cc:00:11")).toEqual({ kind: "mac_part", value: "cc0011" });
    expect(parseMacQuery("10.1.2.3")).toEqual({ kind: "ip", value: "10.1.2.3" });
    expect(parseMacQuery("")).toHaveProperty("error");
    expect(parseMacQuery("ab")).toEqual({ error: "Enter at least 4 hex digits of the MAC address" });
    expect(parseMacQuery("aabbccddeeff00")).toEqual({ error: "A MAC address has 12 hex digits" });
    expect(parseMacQuery("host.example")).toEqual({ error: "Not a MAC address or IPv4 address" });
    expect(parseMacQuery("300.1.2.3")).toEqual({ kind: "mac_part", value: "300123" }); // no IPv4: hex digits like the backend
  });
});

const sighting = (extra: Partial<MacSighting>): MacSighting => ({
  server_id: 1, server_name: "sw", port: "Eth1/1", if_index: 1, vlan: 10, first_seen: "", last_seen: "",
  current: true, port_macs: 1, access: false, ...extra,
});

describe("MAC trace results", () => {
  it("finds the access port and labels ports", () => {
    const t: TracedMac = { mac: "m", last_seen: null, owners: [], ips: [], sightings: [sighting({ port: "Eth1/49" }), sighting({ port: "Eth1/5", access: true })] };
    expect(macLocation(t)?.port).toBe("Eth1/5");
    expect(macLocation({ ...t, sightings: [sighting({ current: false })] })).toBeNull();
    expect(portLabel({ port: "Eth1/5", vlan: 10 })).toBe("Eth1/5 · VLAN 10");
    expect(portLabel({ port: "port 7", vlan: null })).toBe("port 7");
    expect(macTraceLink("aa:bb")).toBe("/mac-trace?q=aa%3Abb");
  });
});

describe("MAC history of a device", () => {
  const row = (mac: string, port: string, current: boolean, ips: string[] = [], vlan: number | null = 10): MacHistoryRow => ({
    mac, port, if_index: 1, vlan, first_seen: "", last_seen: "", current, ips,
  });
  const rows = [row("02:aa:00:00:00:01", "Eth1/7", true, ["10.0.10.21"]), row("02:aa:00:00:00:02", "Eth1/6", true, [], 20), row("02:aa:00:00:00:01", "Eth1/5", false)];

  it("filters by current state and search text", () => {
    expect(filterHistory(rows, { showGone: false, query: "" })).toHaveLength(2);
    expect(filterHistory(rows, { showGone: true, query: "" })).toHaveLength(3);
    expect(filterHistory(rows, { showGone: true, query: "02-aa-00-00-00-01" }).map((r) => r.port)).toEqual(["Eth1/7", "Eth1/5"]);
    expect(filterHistory(rows, { showGone: false, query: "eth1/6" })).toHaveLength(1);
    expect(filterHistory(rows, { showGone: false, query: "10.0.10" })).toHaveLength(1);
    expect(filterHistory(rows, { showGone: false, query: "20" }).map((r) => r.port)).toEqual(["Eth1/6"]);
  });

  it("counts MACs per port", () => {
    const m = macsPerPort([{ port: "Eth1/49", mac: "a" }, { port: "Eth1/49", mac: "b" }, { port: "Eth1/49", mac: "b" }, { port: "Eth1/5", mac: "c" }]);
    expect([m.get("Eth1/49"), m.get("Eth1/5")]).toEqual([2, 1]);
  });

  it("shows the MAC table tab on switches and devices with SNMP", () => {
    expect(tabVisible("macs", ["switch", "snmp"], () => false)).toBe(true);
    expect(tabVisible("macs", ["switch", "ssh"], () => false)).toBe(true); // switches: fixed tab set
    expect(tabVisible("macs", ["linux", "snmp"], () => false)).toBe(true);
    expect(tabVisible("macs", ["linux"], () => false)).toBe(false);
    expect(tabVisible("macs", null, (k) => k === "mac_table")).toBe(true);
  });
});
