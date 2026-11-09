import type { Task, TaskKindInfo } from "../api/types";

export type TaskCategory = TaskKindInfo["category"];

export function taskCategory(task: Task, kinds: TaskKindInfo[]): TaskCategory {
  return kinds.find((k) => k.kind === task.kind)?.category ?? "status";
}

/** Tasks assigned to the server (no explicit servers = all servers), sorted by name. */
export function applicableTasks(tasks: Task[], serverId: number): Task[] {
  return tasks
    .filter((t) => t.server_ids.length === 0 || t.server_ids.includes(serverId))
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** Default selection: enabled monitoring tasks – never actions that change the server. */
export function defaultSelection(tasks: Task[], kinds: TaskKindInfo[]): Set<number> {
  return new Set(tasks.filter((t) => t.enabled && taskCategory(t, kinds) !== "action").map((t) => t.id));
}

/** Selected tasks that change the server (need a confirmation). */
export function selectedActions(tasks: Task[], kinds: TaskKindInfo[], selected: Set<number>): Task[] {
  return tasks.filter((t) => selected.has(t.id) && taskCategory(t, kinds) === "action");
}

export const CATEGORY_ORDER: { id: TaskCategory; label: string }[] = [
  { id: "health", label: "Health" },
  { id: "status", label: "Status" },
  { id: "action", label: "Actions (change the server)" },
];
