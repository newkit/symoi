import { describe, expect, it } from "vitest";
import type { SnmpInterface, SnmpView } from "../api/types";
import { deviceAccessError, formatOctets, formatSpeed, formatUptime, portCounts, snmpAuthLabel, snmpForm, snmpInput, validateSnmp, visibleInterfaces } from "./snmp";
import { kindSupported } from "./runSelection";
import { tabVisible } from "./tabs";

const view = (extra: Partial<SnmpView> = {}): SnmpView => ({
  version: "2c", port: 161, community_set: true, user: "", level: "authPriv",
  auth_protocol: "SHA", auth_password_set: false, priv_protocol: "AES", priv_password_set: false, ...extra,
});

describe("SNMP form", () => {
  it("starts from the stored settings without secrets", () => {
    expect(snmpForm(null)).toMatchObject({ enabled: false, version: "2c", port: "161", useDefault: true });
    expect(snmpForm(null, true).enabled).toBe(true);
    expect(snmpForm(view())).toMatchObject({ enabled: true, useDefault: false, community: "" });
    expect(snmpForm(view({ community_set: false })).useDefault).toBe(true);
  });

  it("validates like the backend", () => {
    const f = { ...snmpForm(null, true), useDefault: false };
    expect(validateSnmp({ ...f, enabled: false }, null)).toBeNull();
    expect(deviceAccessError(true, false, false)).toMatch(/SSH access, SNMP access or both/);
    expect(deviceAccessError(true, true, false)).toBeNull();
    expect(deviceAccessError(true, false, true)).toBeNull();
    expect(deviceAccessError(false, false, false)).toBeNull();
    expect(validateSnmp({ ...f, port: "0" }, null)).toMatch(/port/);
    expect(validateSnmp(f, null)).toMatch(/community string or use the global default/);
    expect(validateSnmp(f, view())).toBeNull(); // stored community is kept
    expect(validateSnmp({ ...f, community: "with space" }, null)).toMatch(/Community/);
    expect(validateSnmp({ ...f, community: 'q"uote' }, null)).toMatch(/Community/);
    expect(validateSnmp({ ...f, community: "ro-Str!ng#1" }, null)).toBeNull();
    expect(validateSnmp({ ...f, useDefault: true }, null)).toBeNull();
    const v3 = { ...f, version: "3" as const, user: "monitor" };
    expect(validateSnmp({ ...v3, user: "" }, null)).toMatch(/user/);
    expect(validateSnmp(v3, null)).toMatch(/Authentication passphrase is required/);
    expect(validateSnmp({ ...v3, auth_password: "short" }, null)).toMatch(/8–64/);
    expect(validateSnmp({ ...v3, auth_password: "12345678" }, null)).toMatch(/Privacy passphrase is required/);
    expect(validateSnmp({ ...v3, auth_password: "12345678", priv_password: "87654321" }, null)).toBeNull();
    expect(validateSnmp({ ...v3, level: "authNoPriv", auth_password: "12345678" }, null)).toBeNull();
    expect(validateSnmp(v3, view({ version: "3", auth_password_set: true, priv_password_set: true }))).toBeNull();
  });

  it("builds the body: empty secrets keep the stored ones", () => {
    expect(snmpInput({ ...snmpForm(null), enabled: false })).toEqual({ enabled: false });
    expect(snmpInput(snmpForm(null, true))).toEqual({ enabled: true, version: "2c", port: 161, community: "" });
    expect(snmpInput({ ...snmpForm(view()), community: "" })).toEqual({ enabled: true, version: "2c", port: 161 });
    expect(snmpInput({ ...snmpForm(view()), community: "new" })).toEqual({ enabled: true, version: "2c", port: 161, community: "new" });
    const v3 = snmpInput({ ...snmpForm(null, true), version: "3", user: " mon ", auth_password: "12345678" });
    expect(v3).toEqual({ enabled: true, version: "3", port: 161, user: "mon", level: "authPriv", auth_protocol: "SHA", priv_protocol: "AES", auth_password: "12345678" });
  });
});

describe("SNMP display helpers", () => {
  it("formats speed, traffic and uptime", () => {
    expect([formatSpeed(null), formatSpeed(100), formatSpeed(2500), formatSpeed(40000)]).toEqual(["–", "100M", "2.5G", "40G"]);
    expect([formatOctets(null), formatOctets(512), formatOctets(1536), formatOctets(9e12)]).toEqual(["–", "512 B", "1.5 KB", "8.2 TB"]);
    expect([formatUptime(null), formatUptime(59 * 60), formatUptime(7200 + 60), formatUptime(3 * 86400 + 5 * 3600)]).toEqual(["–", "59m", "2h 1m", "3d 5h"]);
  });

  const i = (extra: Partial<SnmpInterface>): SnmpInterface => ({
    index: 1, name: "eth-0-1", descr: "eth-0-1", alias: "", if_type: 6, admin: "up", oper: "up", speed_mbps: 10000, mtu: 9216,
    mac: "64:9d:99:11:22:01", in_octets: 1, out_octets: 1, in_errors: 0, out_errors: 0, in_discards: 0, out_discards: 0, ...extra,
  });
  it("filters and counts ports", () => {
    const list = [i({}), i({ index: 2, name: "eth-0-2", alias: "server-07", oper: "down" }), i({ index: 3, name: "eth-0-3", admin: "down", oper: "down" }), i({ index: 100, name: "vlan1", if_type: 136 })];
    expect(visibleInterfaces(list, { onlyUp: true }).map((x) => x.index)).toEqual([1, 100]);
    expect(visibleInterfaces(list, { hideVirtual: true }).map((x) => x.index)).toEqual([1, 2, 3]);
    expect(visibleInterfaces(list, { query: "SERVER-07" }).map((x) => x.index)).toEqual([2]);
    expect(portCounts(list)).toEqual({ up: 2, down: 1, disabled: 1 });
  });
});

describe("switches", () => {
  it("only run SNMP kinds and show the SNMP tabs", () => {
    const sw = ["switch", "snmp"];
    expect(kindSupported({ requires: ["snmp"] }, sw)).toBe(true);
    expect(kindSupported({ requires: [] }, sw)).toBe(false);
    expect(kindSupported({ requires: ["linux"] }, sw)).toBe(false);
    expect(kindSupported({ requires: ["snmp"] }, ["switch"])).toBe(false);
    expect(kindSupported({ requires: ["snmp"] }, ["linux", "snmp"])).toBe(true);
    expect(kindSupported({ requires: ["snmp"] }, null)).toBe(false);
    const none = () => false;
    expect(["overview", "cpu", "logs", "snmp", "tasks", "runs"].filter((t) => tabVisible(t, sw, none))).toEqual(["snmp", "tasks", "runs"]);
    expect(tabVisible("snmp", ["linux"], none)).toBe(false);
    expect(tabVisible("snmp", ["linux", "snmp"], none)).toBe(true);
    // a switch's tabs follow its access: SSH (hardware, MAC table), SNMP (SNMP, MAC table)
    const all = ["overview", "hardware", "snmp", "macs", "tasks", "runs"];
    expect(all.filter((t) => tabVisible(t, ["switch", "ssh"], none))).toEqual(["hardware", "macs", "tasks", "runs"]);
    expect(all.filter((t) => tabVisible(t, ["switch", "snmp", "ssh"], none))).toEqual(["hardware", "snmp", "macs", "tasks", "runs"]);
    expect(tabVisible("snmp", ["switch", "ssh"], (k) => k === "snmp")).toBe(true); // old data stays visible
    expect(tabVisible("hardware", ["linux", "snmp"], none)).toBe(false);
  });
});

describe("snmpAuthLabel", () => {
  it("names the SNMP credential of a device", () => {
    expect(snmpAuthLabel({ snmp: null })).toBe("–");
    expect(snmpAuthLabel({ snmp: view() })).toBe("own community");
    expect(snmpAuthLabel({ snmp: view({ version: "1", community_set: false }) })).toBe("default community");
    expect(snmpAuthLabel({ snmp: view({ version: "3", user: "monitor" }) })).toBe("v3 user monitor");
  });
});
