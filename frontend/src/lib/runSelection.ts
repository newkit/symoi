import type { Server, Task, TaskGroup, TaskKindInfo } from "../api/types";

export function kindInfo(task: Task, kinds: TaskKindInfo[]): TaskKindInfo | undefined {
  return kinds.find((k) => k.kind === task.kind);
}

export function taskGroup(task: Task, kinds: TaskKindInfo[]): TaskGroup {
  return kindInfo(task, kinds)?.group ?? "monitoring";
}

/** Does the task apply to the server? No targets = all servers; else listed servers or members of listed groups. */
export function taskAppliesTo(task: Task, server: Pick<Server, "id" | "group_ids">): boolean {
  if (task.server_ids.length === 0 && task.group_ids.length === 0) return true;
  return task.server_ids.includes(server.id) || task.group_ids.some((g) => server.group_ids.includes(g));
}

/**
 * Does a server with these capabilities support the task kind? Mirrors the backend:
 * requires [] = any server; ["linux"] also runs before detection (null); capability
 * specific kinds need a detected capability.
 */
export function kindSupported(info: Pick<TaskKindInfo, "requires"> | undefined, caps: string[] | null | undefined): boolean {
  const req = info?.requires ?? [];
  if (req.length === 0) return true;
  if (caps == null) return req.length === 1 && req[0] === "linux";
  return req.some((r) => caps.includes(r));
}

type ServerLike = Pick<Server, "id" | "group_ids"> & Partial<Pick<Server, "capabilities">>;

/** Tasks that apply to and are supported by at least one of the servers, sorted by name. */
export function applicableTasks(tasks: Task[], servers: ServerLike[], kinds?: TaskKindInfo[]): Task[] {
  return tasks
    .filter((t) => servers.some((s) => taskAppliesTo(t, s) && (!kinds || kindSupported(kindInfo(t, kinds), s.capabilities))))
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** Enabled tasks of one task group (the "Monitoring" preset is the default selection). */
export function selectGroup(tasks: Task[], kinds: TaskKindInfo[], group: TaskGroup): Set<number> {
  return new Set(tasks.filter((t) => t.enabled && taskGroup(t, kinds) === group).map((t) => t.id));
}

export function defaultSelection(tasks: Task[], kinds: TaskKindInfo[]): Set<number> {
  return selectGroup(tasks, kinds, "monitoring");
}

/** Selected tasks that change the server (need a confirmation). */
export function selectedActions(tasks: Task[], kinds: TaskKindInfo[], selected: Set<number>): Task[] {
  return tasks.filter((t) => selected.has(t.id) && (kindInfo(t, kinds)?.changes_server ?? false));
}

export const GROUP_ORDER: { id: TaskGroup; label: string; hint: string }[] = [
  { id: "monitoring", label: "Monitoring", hint: "collects health and status data" },
  { id: "maintenance", label: "Maintenance", hint: "changes the server" },
  { id: "analyze", label: "Analyze", hint: "evaluates collected data with an LLM" },
];

export function groupLabel(g: TaskGroup): string {
  return GROUP_ORDER.find((x) => x.id === g)?.label ?? g;
}
