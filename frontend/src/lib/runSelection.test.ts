import { describe, expect, it } from "vitest";
import type { Task, TaskKindInfo } from "../api/types";
import { applicableTasks, defaultSelection, selectedActions, taskCategory } from "./runSelection";

const kinds = [
  { kind: "cpu", category: "health" },
  { kind: "updates", category: "status" },
  { kind: "upgrade", category: "action" },
] as TaskKindInfo[];

const task = (id: number, kind: Task["kind"], extra: Partial<Task> = {}): Task =>
  ({ id, name: `t${id}`, kind, server_ids: [], enabled: true, periodic: true, ...extra }) as Task;

describe("run selection", () => {
  const tasks = [
    task(1, "cpu"),
    task(2, "updates"),
    task(3, "upgrade", { periodic: false }),
    task(4, "cpu", { enabled: false }),
    task(5, "cpu", { server_ids: [7] }),
  ];

  it("filters tasks assigned to the server", () => {
    expect(applicableTasks(tasks, 1).map((t) => t.id)).toEqual([1, 2, 3, 4]);
    expect(applicableTasks(tasks, 7).map((t) => t.id)).toEqual([1, 2, 3, 4, 5]);
  });

  it("preselects enabled monitoring tasks but never actions", () => {
    expect([...defaultSelection(applicableTasks(tasks, 1), kinds)].sort()).toEqual([1, 2]);
  });

  it("detects selected actions", () => {
    expect(selectedActions(tasks, kinds, new Set([1, 3])).map((t) => t.id)).toEqual([3]);
    expect(selectedActions(tasks, kinds, new Set([1, 2]))).toEqual([]);
  });

  it("maps categories", () => {
    expect(taskCategory(tasks[2], kinds)).toBe("action");
    expect(taskCategory(task(9, "logs"), kinds)).toBe("status");
  });
});
