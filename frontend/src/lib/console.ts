import type { ConsoleInfo } from "../api/types";

export type ConsoleMode = "ssh" | "mosh";

export interface ConsoleOptions { mode: ConsoleMode; root: boolean; cols: number; rows: number }

/** WebSocket URL of a console session (same host; ws:// or wss:// like the page). */
export function consoleWsUrl(loc: { protocol: string; host: string }, serverId: number, o: ConsoleOptions): string {
  const proto = loc.protocol === "https:" ? "wss:" : "ws:";
  const q = new URLSearchParams({ mode: o.mode, root: String(o.root), cols: String(o.cols), rows: String(o.rows) });
  return `${proto}//${loc.host}/api/console/${serverId}/ws?${q}`;
}

export type ServerMessage = { type: "exit"; code: number | null } | { type: "error"; message: string };

/** Control message from the backend (text frame); unknown ones are ignored. */
export function parseServerMessage(text: string): ServerMessage | null {
  try {
    const v = JSON.parse(text) as Record<string, unknown>;
    if (v.type === "exit") return { type: "exit", code: typeof v.code === "number" ? v.code : null };
    if (v.type === "error" && typeof v.message === "string") return { type: "error", message: v.message };
  } catch {
    /* not JSON */
  }
  return null;
}

/** Servers always have a console; switches only with SSH access. */
export function consoleAvailable(s: { device_type: string; capabilities: string[] | null }): boolean {
  return s.device_type !== "switch" || (s.capabilities ?? []).includes("ssh");
}

/** Why mosh cannot be chosen (null = it can). */
export function moshUnavailable(info: Pick<ConsoleInfo, "mosh_local" | "mosh_remote"> & { switch?: boolean }): string | null {
  if (info.switch) return "switches only offer plain ssh";
  if (!info.mosh_local) return "mosh is not installed on the Symoi host";
  if (info.mosh_remote === false) return "mosh is not installed on the server (package inventory)";
  return null;
}

export function resizeMessage(cols: number, rows: number): string {
  return JSON.stringify({ type: "resize", cols, rows });
}

/** Line shown in the terminal when the session ends. */
export function endMessage(m: ServerMessage | null, closeCode: number): string {
  if (m?.type === "error") return `\r\n\x1b[31m${m.message}\x1b[0m\r\n`;
  if (m?.type === "exit") return `\r\n\x1b[2m[session ended${m.code !== null ? `, exit code ${m.code}` : ""}]\x1b[0m\r\n`;
  return `\r\n\x1b[2m[connection closed${closeCode && closeCode !== 1000 && closeCode !== 1005 ? ` (${closeCode})` : ""}]\x1b[0m\r\n`;
}
