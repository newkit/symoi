import type { CliPort, NetInfoData } from "../api/types";

/** "2 / 2 OK" style summary of a sensor group (null = nothing reported). */
export function okSummary(items: { ok: boolean }[]): { text: string; ok: boolean } | null {
  if (items.length === 0) return null;
  const good = items.filter((i) => i.ok).length;
  return { text: `${good} / ${items.length} OK`, ok: good === items.length };
}

/** Port state class: up, down (not connected), disabled, error. */
export function portState(p: Pick<CliPort, "status">): "up" | "down" | "disabled" | "error" {
  const s = p.status.toLowerCase();
  if (s.startsWith("connected") || s === "up") return "up";
  if (s.startsWith("disabled") || s === "admin-down") return "disabled";
  if (s.includes("err")) return "error";
  return "down";
}

/** Only Ethernet ports (no mgmt / port-channel), up first is not wanted: switch order is kept. */
export function portCountsCli(ports: CliPort[]): { up: number; down: number; disabled: number; error: number } {
  const c = { up: 0, down: 0, disabled: 0, error: 0 };
  for (const p of ports) c[portState(p)]++;
  return c;
}

/** "NE0152T (48x1GE + 4x10GE)" */
export function modelLabel(d: Pick<NetInfoData, "model" | "description">): string | null {
  if (!d.model) return null;
  return d.description ? `${d.model} (${d.description})` : d.model;
}
