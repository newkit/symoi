import type { ConfigFile, ImportReport } from "../api/types";

/** Parse an uploaded configuration file; Error with a readable message otherwise. */
export function parseConfigFile(text: string): ConfigFile {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    throw new Error("The file is not valid JSON");
  }
  const c = v as Partial<ConfigFile> | null;
  if (!c || typeof c !== "object" || c.format !== "symoi-config") throw new Error("This is not a Symoi configuration file");
  return c as ConfigFile;
}

/** Download file name for an export. */
export function exportFileName(secrets: boolean, now = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  const ts = `${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}-${p(now.getHours())}${p(now.getMinutes())}${p(now.getSeconds())}`;
  return `symoi-config-${ts}${secrets ? "" : "-nosecrets"}.json`;
}

const LABELS: Record<string, string> = { servers: "servers", groups: "groups", tasks: "tasks", ssh_keys: "SSH keys", mutes: "mutes" };

/** Lines like "servers: 1 new, 3 updated, 2 deleted" for the confirmation. */
export function summarizeReport(r: ImportReport): string[] {
  const lines = Object.entries(r.changes)
    .map(([k, c]) => {
      const parts = [c.created && `${c.created} new`, c.updated && `${c.updated} updated`, c.deleted && `${c.deleted} deleted`].filter(Boolean);
      return parts.length ? `${LABELS[k] ?? k}: ${parts.join(", ")}` : null;
    })
    .filter((l): l is string => l !== null);
  if (r.settings_changed) lines.push("general settings changed");
  if (r.llm_changed) lines.push("LLM settings changed");
  return lines.length ? lines : ["no changes"];
}

/** Number of objects in a file, e.g. "4 servers, 2 groups, 25 tasks, 1 SSH key". */
export function describeFile(c: ConfigFile): string {
  const n = (x: unknown[] | undefined, one: string, many: string) => `${x?.length ?? 0} ${(x?.length ?? 0) === 1 ? one : many}`;
  return [n(c.servers, "server", "servers"), n(c.groups, "group", "groups"), n(c.tasks, "task", "tasks"), n(c.ssh_keys, "SSH key", "SSH keys")].join(", ");
}
