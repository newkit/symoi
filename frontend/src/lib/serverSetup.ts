import type { Server, Task, TaskKindInfo } from "../api/types";
import { kindInfo, kindSupported, taskAppliesTo } from "./runSelection";

/** Capabilities that can be selected in the server dialog (detected by the OS information task). */
export const KNOWN_CAPABILITIES: { id: string; label: string; group: "System" | "Virtualization" | "Services" }[] = [
  { id: "linux", label: "Linux", group: "System" },
  { id: "bsd", label: "BSD", group: "System" },
  { id: "freebsd", label: "FreeBSD", group: "System" },
  { id: "pfsense", label: "pfSense", group: "System" },
  { id: "opnsense", label: "OPNsense", group: "System" },
  { id: "proxmox", label: "Proxmox VE", group: "Virtualization" },
  { id: "pbs", label: "Proxmox Backup Server", group: "Services" },
  { id: "libvirt", label: "libvirt", group: "Virtualization" },
  { id: "lxc", label: "LXC / LXD / Incus", group: "Virtualization" },
  { id: "docker", label: "Docker", group: "Virtualization" },
  { id: "podman", label: "Podman", group: "Virtualization" },
  { id: "lvm", label: "LVM", group: "Services" },
  { id: "apache", label: "Apache", group: "Services" },
  { id: "nginx", label: "nginx", group: "Services" },
];

/** pfSense / OPNsense / FreeBSD imply bsd; clearing bsd clears them too. Linux and BSD exclude each other. */
export function toggleCapability(caps: string[] | null, id: string): string[] {
  const cur = new Set(caps ?? []);
  const bsdFamily = ["freebsd", "pfsense", "opnsense"];
  if (cur.has(id)) {
    cur.delete(id);
    if (id === "bsd") bsdFamily.forEach((x) => cur.delete(x));
  } else {
    cur.add(id);
    if (bsdFamily.includes(id) || id === "bsd") {
      cur.add("bsd");
      cur.delete("linux");
    }
    if (id === "linux") ["bsd", ...bsdFamily].forEach((x) => cur.delete(x));
  }
  return [...cur].sort();
}

type ServerRef = Pick<Server, "id" | "group_ids">;

/**
 * Sensible default: a task is selected if its targets (all servers / the server's groups /
 * the server itself) include the server and the server has what the task needs.
 */
export function defaultTaskSelection(tasks: Task[], kinds: TaskKindInfo[], server: ServerRef, caps: string[] | null): Record<number, boolean> {
  return Object.fromEntries(tasks.map((t) => [t.id, taskAppliesTo(t, server) && kindSupported(kindInfo(t, kinds), caps)]));
}

/** Tasks whose assignment must change so that exactly the selected tasks run on the server. */
export function selectionChanges(tasks: Task[], server: ServerRef, selected: Record<number, boolean>): { task: Task; runs: boolean }[] {
  return tasks.filter((t) => t.id in selected && selected[t.id] !== taskAppliesTo(t, server)).map((t) => ({ task: t, runs: selected[t.id] }));
}
