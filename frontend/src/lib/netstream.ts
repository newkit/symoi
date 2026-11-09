import type { NetLine } from "../api/types";

/** Maximum number of lines kept in the output panes. */
export const MAX_LINES = 4000;

/**
 * Packet classification for coloring. tshark prints the protocol as a
 * column ("TLSv1.3", "DNS", "TCP", …), tcpdump embeds it in the summary
 * ("Flags [S]" for TCP, "UDP, length", "ICMP", …). Best effort by design.
 */
export type LineClass = "tcp" | "udp" | "icmp" | "arp" | "dns" | "tls" | "ssh" | "http" | "error" | "info" | "other";

const LINE_CLASSES: Record<LineClass, string> = {
  tcp: "text-zinc-700 dark:text-zinc-300",
  udp: "text-emerald-700 dark:text-emerald-300",
  icmp: "text-sky-700 dark:text-sky-300",
  arp: "text-fuchsia-700 dark:text-fuchsia-300",
  dns: "text-violet-700 dark:text-violet-300",
  tls: "text-amber-700 dark:text-amber-300",
  ssh: "text-rose-700 dark:text-rose-300",
  http: "text-blue-700 dark:text-blue-300",
  error: "text-red-600 dark:text-red-400",
  info: "text-zinc-400 dark:text-zinc-500 italic",
  other: "",
};

export function lineClass(cls: LineClass): string {
  return LINE_CLASSES[cls];
}

/** tcpdump/tshark banners and exit statistics on stderr are informational. */
const INFO_RE =
  /^(?:(?:tcpdump|tshark|dumpcap|sudo|ssh):\s*)?(listening|captured on|running as user|auto-stopped|\d+ packets (?:captured|received|dropped))/i;

export function classify(text: string, err: boolean): LineClass {
  if (err) return INFO_RE.test(text.trim()) ? "info" : "error";
  if (/ARP\b|arp who-has|arp reply/i.test(text)) return "arp";
  if (/ICMP/i.test(text)) return "icmp";
  if (/DNS|\bA\? |\bPTR\? |\bAAAA\? |Standard query/i.test(text)) return "dns";
  if (/TLS|SSL|handshake|ClientHello|ServerHello/i.test(text)) return "tls";
  if (/\bSSH\b|\bsshd\b/i.test(text)) return "ssh";
  if (/HTTP|GET |POST |PUT |DELETE |HEAD /i.test(text)) return "http";
  if (/\bUDP\b/i.test(text)) return "udp";
  if (/Flags \[|\bTCP\b/i.test(text)) return "tcp";
  return "other";
}

/**
 * tshark (-t ad) and tcpdump (-tt) prefix every line with the packet
 * timestamp of the *remote* server. The backend already strips and
 * synchronizes it (see README "Network Analysis – time synchronization");
 * this is only a defensive fallback in case a tool prints a timestamp the
 * backend did not recognize.
 */
const TS_PREFIX = /^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:\.\d+)?\s+/;

export function stripTimestamp(text: string): string {
  return text.replace(TS_PREFIX, "");
}

/**
 * One absolute timestamp per line, "21:26:39.655" – the capture time on the
 * Symoi controller clock, formatted in the browser's time zone (default) or
 * the IANA time zone configured in Settings.
 */
export function formatTime(iso: string, timeZone?: string): string {
  try {
    return new Intl.DateTimeFormat("en-GB", {
      hourCycle: "h23",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      fractionalSecondDigits: 3,
      ...(timeZone ? { timeZone } : {}),
    }).format(new Date(iso));
  } catch {
    // unknown time zone or unsupported options: fall back to the ISO string
    const m = /T(\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?)/.exec(iso);
    return m ? m[1] : iso;
  }
}

/** A line prepared for display: stripped text, time column and class. */
export interface DisplayLine {
  key: string;
  serverId: number;
  serverName: string;
  err: boolean;
  text: string;
  ts: string;
  cls: LineClass;
}

export function toDisplayLine(l: NetLine): DisplayLine {
  return {
    key: `${l.seq}-${l.server_id}`,
    serverId: l.server_id,
    serverName: l.server_name,
    err: l.err,
    text: stripTimestamp(l.text),
    ts: l.ts,
    cls: classify(l.text, l.err),
  };
}

/**
 * Append lines (oldest first), sort by receive time and cap the buffer.
 * RFC3339 strings with the same format sort chronologically as text.
 */
export function appendLines(buffer: DisplayLine[], incoming: NetLine[]): DisplayLine[] {
  const merged = buffer.concat(incoming.map(toDisplayLine));
  merged.sort((a, b) => (a.ts === b.ts ? a.key.localeCompare(b.key) : a.ts < b.ts ? -1 : 1));
  return merged.length > MAX_LINES ? merged.slice(merged.length - MAX_LINES) : merged;
}

/** Short label for a server name chip (first label of the host name). */
export function shortName(name: string): string {
  return name.split(".")[0] ?? name;
}

/** Width every server name is padded to, so the output columns align. */
export function nameWidth(names: Iterable<string>): number {
  let w = 0;
  for (const n of names) w = Math.max(w, shortName(n).length);
  return w;
}

/** Pad a server name for the aligned name column (monospace output pane). */
export function padName(name: string, width: number): string {
  return shortName(name).padEnd(width);
}
