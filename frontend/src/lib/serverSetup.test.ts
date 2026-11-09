import { describe, expect, it } from "vitest";
import type { Task, TaskKindInfo } from "../api/types";
import { defaultTaskSelection, selectionChanges, toggleCapability } from "./serverSetup";

const kinds = [
  { kind: "cpu", group: "monitoring", requires: [] },
  { kind: "disk_io", group: "monitoring", requires: ["linux"] },
  { kind: "webserver", group: "monitoring", requires: ["apache", "nginx"] },
  { kind: "lvm", group: "monitoring", requires: ["lvm"] },
  { kind: "reboot", group: "maintenance", requires: [] },
] as unknown as TaskKindInfo[];

const task = (id: number, kind: string, extra: Partial<Task> = {}): Task =>
  ({ id, name: kind, kind, all_servers: true, server_ids: [], group_ids: [], excluded_server_ids: [], ...extra }) as unknown as Task;

describe("server setup", () => {
  const tasks = [task(1, "cpu"), task(2, "disk_io"), task(3, "webserver"), task(4, "lvm"), task(5, "reboot"), task(6, "cpu", { all_servers: false, server_ids: [9] }), task(7, "cpu", { all_servers: false, group_ids: [20] })];
  const newServer = { id: -1, group_ids: [] };

  it("selects the tasks the capabilities support", () => {
    expect(defaultTaskSelection(tasks, kinds, newServer, ["linux", "nginx"])).toEqual({ 1: true, 2: true, 3: true, 4: false, 5: true, 6: false, 7: false });
    expect(defaultTaskSelection(tasks, kinds, newServer, ["bsd", "freebsd", "pfsense"])).toEqual({ 1: true, 2: false, 3: false, 4: false, 5: true, 6: false, 7: false });
    // not probed: generic and Linux tasks (they run before detection), nothing capability specific
    expect(defaultTaskSelection(tasks, kinds, newServer, null)).toEqual({ 1: true, 2: true, 3: false, 4: false, 5: true, 6: false, 7: false });
    // member of group 20
    expect(defaultTaskSelection(tasks, kinds, { id: -1, group_ids: [20] }, ["linux"])[7]).toBe(true);
  });

  it("computes the assignment changes", () => {
    const sel = { 1: true, 2: false, 3: true, 4: false, 5: true, 6: true, 7: false };
    const ch = selectionChanges(tasks, newServer, sel);
    expect(ch.map((c) => [c.task.id, c.runs])).toEqual([
      [2, false], // all servers -> excluded
      [4, false],
      [6, true], // explicit entry
    ]);
  });

  it("keeps the capability set consistent", () => {
    expect(toggleCapability(null, "nginx")).toEqual(["nginx"]);
    expect(toggleCapability(["linux", "nginx"], "pfsense")).toEqual(["bsd", "nginx", "pfsense"]);
    expect(toggleCapability(["bsd", "pfsense"], "linux")).toEqual(["linux"]);
    expect(toggleCapability(["bsd", "freebsd", "pfsense"], "bsd")).toEqual([]);
    expect(toggleCapability(["linux", "lvm"], "lvm")).toEqual(["linux"]);
  });
});
