import { describe, expect, it } from "vitest";
import { tabVisible } from "./tabs";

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
});
