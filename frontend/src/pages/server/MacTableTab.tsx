import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { api } from "../../api/client";
import type { MacTableData, ResultPoint } from "../../api/types";
import { EmptyState, ErrorBox, Section, Spinner, Toggle } from "../../components/ui";
import { formatDateTime, relativeTime } from "../../lib/format";
import { filterHistory, macTraceLink, macsPerPort } from "../../lib/macs";
import { useAsync } from "../../lib/useAsync";
import type { TabProps } from "./ServerDetailPage";

const SOURCE: Record<string, string> = { "q-bridge": "Q-BRIDGE-MIB (per VLAN)", bridge: "BRIDGE-MIB (no VLAN)", cli: "switch CLI over SSH" };

export function MacTableTab({ serverId, detail }: TabProps) {
  const p = detail.latest.mac_table as ResultPoint<MacTableData> | undefined;
  const hist = useAsync(() => api.macHistory(serverId), [serverId, p?.collected_at]);
  const [showGone, setShowGone] = useState(false);
  const [query, setQuery] = useState("");
  const rows = useMemo(() => filterHistory(hist.data?.rows ?? [], { showGone, query }), [hist.data, showGone, query]);
  const perPort = useMemo(() => macsPerPort((hist.data?.rows ?? []).filter((r) => r.current)), [hist.data]);

  if (!p)
    return (
      <Section>
        <EmptyState title="No MAC table collected yet">Make sure the "MAC address table" task targets this device, then run it.</EmptyState>
      </Section>
    );
  const d = p.data;
  return (
    <div className="space-y-4">
      <Section title={`MAC table · updated ${relativeTime(p.collected_at)}${d.source ? ` · ${SOURCE[d.source] ?? d.source}` : ""}`}>
        {!d.available ? (
          <ErrorBox error={d.error ?? "No SNMP response"} />
        ) : !d.source ? (
          <EmptyState title="This device reports no forwarding table">
            Switches answer BRIDGE-MIB / Q-BRIDGE-MIB over SNMP or "show mac address-table" over SSH; servers and routers usually only have an ARP table (below).
          </EmptyState>
        ) : null}
        {hist.loading && !hist.data ? (
          <Spinner />
        ) : hist.error ? (
          <ErrorBox error={hist.error} onRetry={() => void hist.reload()} />
        ) : (hist.data?.rows.length ?? 0) > 0 ? (
          <>
            <div className="mb-3 flex flex-wrap items-center gap-4">
              <Toggle checked={showGone} onChange={setShowGone} label="Also MACs no longer seen" />
              <input className="input w-64 py-1" placeholder="Search MAC, port, VLAN, IP…" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Search MAC table" />
              <span className="text-xs text-zinc-500">
                {rows.length} of {hist.data!.rows.length}
                {hist.data!.truncated ? " (history truncated)" : ""}
              </span>
            </div>
            {rows.length === 0 ? (
              <EmptyState title="No entry matches the filter" />
            ) : (
              <div className="overflow-x-auto">
                <table className="table-base">
                  <thead>
                    <tr>
                      <th>MAC</th>
                      <th>Port</th>
                      <th>VLAN</th>
                      <th>IP</th>
                      <th>First seen</th>
                      <th>Last seen</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r) => {
                      const n = perPort.get(r.port) ?? 0;
                      return (
                        <tr key={`${r.mac}|${r.port}|${r.vlan}`} className={r.current ? "" : "text-zinc-400"}>
                          <td className="font-mono text-xs">
                            <Link to={macTraceLink(r.mac)} className="text-blue-700 hover:underline dark:text-blue-300" title="Trace this MAC">
                              {r.mac}
                            </Link>
                          </td>
                          <td className="whitespace-nowrap text-xs">
                            {r.port}
                            {r.current && n > 1 && (
                              <span className="ml-1 rounded bg-zinc-100 px-1 text-[10px] text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400" title="MAC addresses on this port – many usually means an uplink">
                                {n} MACs
                              </span>
                            )}
                          </td>
                          <td className="text-xs">{r.vlan ?? "–"}</td>
                          <td className="font-mono text-xs">{r.ips.join(", ") || "–"}</td>
                          <td className="text-xs" title={formatDateTime(r.first_seen)}>{relativeTime(r.first_seen)}</td>
                          <td className="text-xs" title={formatDateTime(r.last_seen)}>{r.current ? "now" : relativeTime(r.last_seen)}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            <p className="help mt-2">"now" = in the latest MAC table. Entries not seen for longer than the retention period are removed.</p>
          </>
        ) : null}
      </Section>
      {d.available && d.arp.length > 0 && (
        <Section title={`ARP table (${d.arp.length})`}>
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead>
                <tr>
                  <th>IP</th>
                  <th>MAC</th>
                  <th>Interface</th>
                </tr>
              </thead>
              <tbody>
                {d.arp.map((a) => (
                  <tr key={`${a.ip}|${a.mac}`}>
                    <td className="font-mono text-xs">{a.ip}</td>
                    <td className="font-mono text-xs">
                      <Link to={macTraceLink(a.mac)} className="text-blue-700 hover:underline dark:text-blue-300">
                        {a.mac}
                      </Link>
                    </td>
                    <td className="text-xs">{a.interface ?? (a.if_index != null ? `ifIndex ${a.if_index}` : "–")}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Section>
      )}
    </div>
  );
}
