import type { Server, Task, TaskGroup, TaskKindInfo } from "../api/types";

export function kindInfo(task: Task, kinds: TaskKindInfo[]): TaskKindInfo | undefined {
  return kinds.find((k) => k.kind === task.kind);
}

export function taskGroup(task: Task, kinds: TaskKindInfo[]): TaskGroup {
  return kindInfo(task, kinds)?.group ?? "monitoring";
}

/** Task targets (the same in the task dialog and the per-server task list; mirrors the backend). */
export type Targets = Pick<Task, "all_servers" | "server_ids" | "group_ids" | "excluded_server_ids">;
type ServerRef = Pick<Server, "id" | "group_ids">;

/** Included through "all servers" or one of its groups (not through its own entry). */
export function includedImplicitly(t: Targets, server: ServerRef): boolean {
  return t.all_servers || t.group_ids.some((g) => server.group_ids.includes(g));
}

/** Does the task apply to the server? (all servers OR listed OR in a listed group) and not excluded. */
export function taskAppliesTo(t: Targets, server: ServerRef): boolean {
  return !(t.excluded_server_ids ?? []).includes(server.id) && (t.server_ids.includes(server.id) || includedImplicitly(t, server));
}

/** Why a task applies (or not) to a server – for hints next to the checkboxes. */
export function targetReason(t: Targets, server: ServerRef, groupName: (id: number) => string): string {
  if ((t.excluded_server_ids ?? []).includes(server.id)) return "excluded";
  if (t.server_ids.includes(server.id)) return "selected";
  if (t.all_servers) return "all servers";
  const g = t.group_ids.find((id) => server.group_ids.includes(id));
  return g === undefined ? "" : `group ${groupName(g)}`;
}

/**
 * Make the task run (or not run) on one server, changing as little as possible: an own entry is
 * added/removed; a server included via "all servers" or a group is excluded / no longer excluded.
 */
export function setServerTarget<T extends Targets>(t: T, server: ServerRef, run: boolean): T {
  const without = (xs: number[]) => xs.filter((x) => x !== server.id);
  const next = { ...t, server_ids: without(t.server_ids), excluded_server_ids: without(t.excluded_server_ids ?? []) };
  const implicit = includedImplicitly(next, server);
  if (run && !implicit) next.server_ids = [...next.server_ids, server.id].sort((a, b) => a - b);
  if (!run && implicit) next.excluded_server_ids = [...next.excluded_server_ids, server.id].sort((a, b) => a - b);
  return next;
}

/** Short description of the targets, e.g. "All servers except 2", "group web, db1". */
export function targetsSummary(t: Targets, groupName: (id: number) => string, serverName: (id: number) => string): string {
  const parts = [...(t.all_servers ? ["All servers"] : []), ...t.group_ids.map((g) => `group ${groupName(g)}`), ...t.server_ids.map(serverName)];
  if (parts.length === 0) return "No servers";
  const ex = t.excluded_server_ids ?? [];
  return parts.join(", ") + (ex.length ? ` except ${ex.map(serverName).join(", ")}` : "");
}

/**
 * Does a server with these capabilities support the task kind? Mirrors the backend:
 * requires [] = any server; ["linux"] also runs before detection (null); capability
 * specific kinds need a detected capability; switches only run kinds that require one of
 * their capabilities (snmp).
 */
export function kindSupported(info: Pick<TaskKindInfo, "requires"> | undefined, caps: string[] | null | undefined): boolean {
  const req = info?.requires ?? [];
  // switches only run kinds made for them (requires one of their capabilities, e.g. snmp)
  if (caps?.includes("switch")) return req.some((r) => r !== "switch" && caps.includes(r));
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

/** The run dialog's "Check only" switch applies to selected release upgrade tasks. */
export function hasReleaseUpgrade(tasks: Task[], selected: Set<number>): boolean {
  return tasks.some((t) => selected.has(t.id) && t.kind === "release_upgrade");
}

/**
 * Tasks that change the server in this run: a release upgrade in check-only
 * mode only reports, so it needs no confirmation.
 */
export function effectiveActions(actions: Task[], checkOnly: boolean): Task[] {
  return actions.filter((t) => !(t.kind === "release_upgrade" && checkOnly));
}

/** Per-run parameter overrides sent with the run request. */
export function runOverrides(tasks: Task[], selected: Set<number>, checkOnly: boolean): Record<string, unknown> | undefined {
  return hasReleaseUpgrade(tasks, selected) ? { check_only: checkOnly } : undefined;
}
