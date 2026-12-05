import type { MacHistoryRow, MacSighting, MacEntry, TracedMac } from "../api/types";

export type MacQuery = { kind: "mac" | "mac_part" | "ip"; value: string } | { error: string };

/** Same rules as the backend (macs.rs TraceQuery::parse). */
export function parseMacQuery(input: string): MacQuery {
  const q = input.trim();
  if (!q) return { error: "Enter a MAC address (or a part of it) or an IP address" };
  const ip = q.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ip && ip.slice(1).every((o) => Number(o) <= 255)) return { kind: "ip", value: ip.slice(1).map(Number).join(".") };
  if (q.length > 32) return { error: "The search is too long" };
  const hex = q.replace(/[:.\- ]/g, "").toLowerCase();
  if (!/^[0-9a-f]*$/.test(hex)) return { error: "Not a MAC address or IPv4 address" };
  if (hex.length === 12) return { kind: "mac", value: hex.match(/../g)!.join(":") };
  if (hex.length < 4) return { error: "Enter at least 4 hex digits of the MAC address" };
  if (hex.length > 12) return { error: "A MAC address has 12 hex digits" };
  return { kind: "mac_part", value: hex };
}

/** Where the host is now: the likely access port (null = not seen currently). */
export function macLocation(t: TracedMac): MacSighting | null {
  return t.sightings.find((s) => s.access) ?? null;
}

/** "Eth1/5 · VLAN 10" */
export function portLabel(s: { port: string; vlan: number | null }): string {
  return s.vlan != null ? `${s.port} · VLAN ${s.vlan}` : s.port;
}

/** Device history: current entries only unless `showGone`, text search over MAC, port, VLAN, IPs. */
export function filterHistory(rows: MacHistoryRow[], opts: { showGone: boolean; query: string }): MacHistoryRow[] {
  const q = opts.query.trim().toLowerCase();
  const qHex = q.replace(/[:.\-]/g, "");
  return rows.filter(
    (r) =>
      (opts.showGone || r.current) &&
      (!q ||
        r.port.toLowerCase().includes(q) ||
        (qHex.length > 0 && r.mac.replace(/:/g, "").includes(qHex)) ||
        String(r.vlan ?? "") === q ||
        r.ips.some((ip) => ip.startsWith(q))),
  );
}

/** MAC addresses per port (current table): many = uplink / trunk. */
export function macsPerPort(entries: Pick<MacEntry, "port" | "mac">[]): Map<string, number> {
  const m = new Map<string, Set<string>>();
  for (const e of entries) m.set(e.port, (m.get(e.port) ?? new Set()).add(e.mac));
  return new Map([...m].map(([p, s]) => [p, s.size]));
}

/** Link to the MAC trace page for a MAC or IP. */
export function macTraceLink(q: string): string {
  return `/mac-trace?q=${encodeURIComponent(q)}`;
}
