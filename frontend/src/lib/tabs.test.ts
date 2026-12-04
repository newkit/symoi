import { describe, expect, it } from "vitest";
import { tabVisible } from "./tabs";
import { pbsTile } from "../pages/server/BackupTabs";
import type { PbsData } from "../api/types";

describe("server tabs by capability", () => {
  const none = () => false;
  it("shows generic tabs everywhere", () => {
    for (const caps of [null, [], ["freebsd", "bsd", "pfsense"]]) {
      expect(tabVisible("cpu", caps, none)).toBe(true);
      expect(tabVisible("disk", caps, none)).toBe(true);
      expect(tabVisible("logs", caps, none)).toBe(true);
    }
  });
  it("hides Linux tabs on BSD and capability tabs without the capability", () => {
    const pf = ["freebsd", "bsd", "pfsense"];
    expect(tabVisible("disk_io", pf, none)).toBe(false);
    expect(tabVisible("updates", pf, none)).toBe(false);
    expect(tabVisible("firewall", pf, none)).toBe(true);
    expect(tabVisible("web", pf, none)).toBe(false);
    const web = ["linux", "nginx", "podman"];
    expect(tabVisible("web", web, none)).toBe(true);
    expect(tabVisible("containers", web, none)).toBe(true);
    expect(tabVisible("vms", web, none)).toBe(false);
    expect(tabVisible("proxmox", web, () => true)).toBe(false); // capability gone: old data does not count
    expect(tabVisible("lvm", ["linux", "lvm"], none)).toBe(true);
    expect(tabVisible("lvm", web, none)).toBe(false);
    expect(tabVisible("lxc", ["linux", "lxc"], none)).toBe(true);
    expect(tabVisible("lxc", pf, none)).toBe(false);
  });
  it("before detection: Linux tabs, capability tabs only with data", () => {
    expect(tabVisible("net_io", null, none)).toBe(true);
    expect(tabVisible("containers", null, none)).toBe(false);
    expect(tabVisible("containers", null, (k) => k === "containers")).toBe(true);
    expect(tabVisible("firewall", undefined, (k) => k === "opnsense")).toBe(true);
  });
  it("Proxmox Backup Server tab only with the pbs capability", () => {
    expect(tabVisible("pbs", ["linux", "pbs"], none)).toBe(true);
    expect(tabVisible("pbs", ["linux", "proxmox"], none)).toBe(false);
    expect(tabVisible("pbs", null, (k) => k === "pbs")).toBe(true);
    // the backup coverage is shown in the Proxmox VE tab
    expect(tabVisible("proxmox", null, (k) => k === "backup_coverage")).toBe(true);
  });
  it("PBS overview tile: fullest datastore and problems", () => {
    const ds = (used: number) => ({ name: "s", path: "", total_bytes: 100, used_bytes: used, avail_bytes: 100 - used }) as PbsData["datastores"][number];
    const g = (stale: boolean, ignored: boolean, verify: "ok" | "failed" | null) => ({ store: "s", ns: "", kind: "vm", id: "1", count: 1, stale, ignored, verify_state: verify }) as PbsData["groups"][number];
    const d = { available: true, datastores: [ds(40), ds(90)], groups: [g(true, false, null), g(true, true, null), g(false, false, "failed")] } as PbsData;
    expect(pbsTile(d)).toEqual({ value: "90.0%", sub: "fullest datastore · 3 groups · 1 outdated · 1 failed verify" });
    expect(pbsTile({ ...d, available: false }).value).toBe("–");
  });
});
