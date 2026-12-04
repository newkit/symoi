import { describe, expect, it } from "vitest";
import type { Task, TaskKindInfo } from "../api/types";
import { applicableTasks, defaultSelection, effectiveActions, hasReleaseUpgrade, kindSupported, runOverrides, setServerTarget, targetReason, targetsSummary, selectGroup, selectedActions, taskAppliesTo, taskGroup } from "./runSelection";

const kinds = [
  { kind: "cpu", group: "monitoring", category: "health", changes_server: false },
  { kind: "updates", group: "monitoring", category: "status", changes_server: false },
  { kind: "upgrade", group: "maintenance", category: "maintenance", changes_server: true },
  { kind: "reboot", group: "maintenance", category: "maintenance", changes_server: true },
  { kind: "log_analysis", group: "analyze", category: "analyze", changes_server: false },
] as TaskKindInfo[];

const task = (id: number, kind: Task["kind"], extra: Partial<Task> = {}): Task =>
  ({
    id, name: `t${id}`, kind, server_ids: [], group_ids: [], excluded_server_ids: [], enabled: true, periodic: true,
    all_servers: !(extra.server_ids?.length || extra.group_ids?.length),
    ...extra,
  }) as Task;

describe("run selection", () => {
  const tasks = [
    task(1, "cpu"),
    task(2, "updates"),
    task(3, "upgrade", { periodic: false }),
    task(4, "cpu", { enabled: false }),
    task(5, "cpu", { server_ids: [7] }),
    task(6, "log_analysis", { periodic: false }),
    task(7, "reboot", { group_ids: [20] }),
  ];
  const s1 = { id: 1, group_ids: [] };
  const s7 = { id: 7, group_ids: [] };
  const inGroup = { id: 9, group_ids: [20] };

  it("targets servers and groups", () => {
    expect(taskAppliesTo(task(1, "cpu"), s1)).toBe(true);
    expect(taskAppliesTo(task(1, "cpu", { server_ids: [7] }), s1)).toBe(false);
    expect(taskAppliesTo(task(1, "cpu", { group_ids: [20] }), inGroup)).toBe(true);
    expect(taskAppliesTo(task(1, "cpu", { group_ids: [21] }), inGroup)).toBe(false);
  });

  it("lists tasks applying to any of the servers", () => {
    expect(applicableTasks(tasks, [s1]).map((t) => t.id)).toEqual([1, 2, 3, 4, 6]);
    expect(applicableTasks(tasks, [s7]).map((t) => t.id)).toEqual([1, 2, 3, 4, 5, 6]);
    expect(applicableTasks(tasks, [s1, inGroup]).map((t) => t.id)).toEqual([1, 2, 3, 4, 6, 7]);
  });

  it("preselects enabled monitoring tasks only", () => {
    expect([...defaultSelection(applicableTasks(tasks, [s1]), kinds)].sort()).toEqual([1, 2]);
    expect([...selectGroup(tasks, kinds, "maintenance")].sort()).toEqual([3, 7]);
    expect([...selectGroup(tasks, kinds, "analyze")]).toEqual([6]);
  });

  it("detects selected tasks that change the server", () => {
    expect(selectedActions(tasks, kinds, new Set([1, 3, 6, 7])).map((t) => t.id)).toEqual([3, 7]);
    expect(selectedActions(tasks, kinds, new Set([1, 6]))).toEqual([]);
  });

  it("maps task groups", () => {
    expect(taskGroup(tasks[2], kinds)).toBe("maintenance");
    expect(taskGroup(tasks[5], kinds)).toBe("analyze");
    expect(taskGroup(task(9, "logs"), kinds)).toBe("monitoring");
  });

  it("filters by server capabilities", () => {
    const k = [
      { kind: "cpu", group: "monitoring", requires: [] },
      { kind: "disk_io", group: "monitoring", requires: ["linux"] },
      { kind: "webserver", group: "monitoring", requires: ["apache", "nginx"] },
    ] as unknown as TaskKindInfo[];
    expect(kindSupported(k[0], null)).toBe(true);
    expect(kindSupported(k[1], null)).toBe(true);
    expect(kindSupported(k[2], null)).toBe(false);
    expect(kindSupported(k[1], ["freebsd", "bsd", "pfsense"])).toBe(false);
    expect(kindSupported(k[2], ["linux", "nginx"])).toBe(true);
    expect(kindSupported(undefined, null)).toBe(true);
    const ts = [task(1, "cpu"), task(2, "disk_io"), task(3, "webserver")];
    const ids = (caps: string[] | null) => applicableTasks(ts, [{ id: 1, group_ids: [], capabilities: caps }], k).map((t) => t.id);
    expect(ids(null)).toEqual([1, 2]);
    expect(ids(["linux", "apache"])).toEqual([1, 2, 3]);
    expect(ids(["freebsd", "bsd"])).toEqual([1]);
    // a group: the union over its servers
    expect(applicableTasks(ts, [{ id: 1, group_ids: [], capabilities: ["bsd"] }, { id: 2, group_ids: [], capabilities: ["linux", "nginx"] }], k).length).toBe(3);
  });

  it("targets: all servers, exclusions, nowhere", () => {
    const t = (all: boolean, servers: number[], groups: number[], excluded: number[]) =>
      ({ all_servers: all, server_ids: servers, group_ids: groups, excluded_server_ids: excluded });
    const s1 = { id: 1, group_ids: [10] };
    const s2 = { id: 2, group_ids: [] };
    expect(taskAppliesTo(t(false, [], [], []), s1)).toBe(false);
    expect(taskAppliesTo(t(true, [], [], [1]), s1)).toBe(false);
    expect(taskAppliesTo(t(true, [], [], [1]), s2)).toBe(true);
    expect(taskAppliesTo(t(false, [], [10], []), s1)).toBe(true);
    // toggling changes as little as possible and always gives the requested state
    expect(setServerTarget(t(false, [2], [], []), s1, true)).toEqual(t(false, [1, 2], [], []));
    expect(setServerTarget(t(false, [1], [], []), s1, false)).toEqual(t(false, [], [], []));
    expect(setServerTarget(t(true, [], [], []), s1, false)).toEqual(t(true, [], [], [1]));
    expect(setServerTarget(t(true, [], [], [1]), s1, true)).toEqual(t(true, [], [], []));
    expect(setServerTarget(t(false, [], [10], []), s1, false)).toEqual(t(false, [], [10], [1]));
    for (const start of [t(true, [1], [10], []), t(false, [], [], [1]), t(false, [1], [10], [1])]) {
      for (const run of [true, false]) expect(taskAppliesTo(setServerTarget(start, s1, run), s1)).toBe(run);
    }
    const g = (id: number) => (id === 10 ? "web" : `#${id}`);
    const n = (id: number) => `s${id}`;
    expect(targetReason(t(false, [], [10], []), s1, g)).toBe("group web");
    expect(targetReason(t(true, [], [], [1]), s1, g)).toBe("excluded");
    expect(targetsSummary(t(true, [], [], [1, 2]), g, n)).toBe("All servers except s1, s2");
    expect(targetsSummary(t(false, [2], [10], []), g, n)).toBe("group web, s2");
    expect(targetsSummary(t(false, [], [], []), g, n)).toBe("No servers");
  });
});

describe("release upgrade check switch", () => {
  const up = task(8, "release_upgrade", { periodic: false });
  const reboot = task(9, "reboot", { periodic: false });
  const tasks = [task(1, "cpu"), up, reboot];

  it("only applies when a release upgrade is selected", () => {
    expect(hasReleaseUpgrade(tasks, new Set([1, 9]))).toBe(false);
    expect(runOverrides(tasks, new Set([1, 9]), true)).toBeUndefined();
    expect(runOverrides(tasks, new Set([8]), true)).toEqual({ check_only: true });
    expect(runOverrides(tasks, new Set([8]), false)).toEqual({ check_only: false });
  });

  it("check only needs no confirmation, the real upgrade does", () => {
    expect(effectiveActions([up, reboot], true)).toEqual([reboot]);
    expect(effectiveActions([up, reboot], false)).toEqual([up, reboot]);
  });
});
