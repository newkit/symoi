import { useMemo, useState } from "react";
import type { ResultPoint, SnmpData, SnmpInterface } from "../../api/types";
import { EmptyState, ErrorBox, Section, Toggle } from "../../components/ui";
import { relativeTime } from "../../lib/format";
import { PLATFORM_LABELS, formatOctets, formatSpeed, formatUptime, portCounts, visibleInterfaces } from "../../lib/snmp";
import type { TabProps } from "./ServerDetailPage";

function State({ i }: { i: SnmpInterface }) {
  const cls =
    i.admin === "down"
      ? "bg-zinc-100 text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400"
      : i.oper === "up"
        ? "bg-green-100 text-green-800 dark:bg-green-900/40 dark:text-green-300"
        : "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300";
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${cls}`}>{i.admin === "down" ? "disabled" : i.oper}</span>;
}

export function SnmpTab({ detail }: TabProps) {
  const p = detail.latest.snmp as ResultPoint<SnmpData> | undefined;
  const [onlyUp, setOnlyUp] = useState(false);
  const [hideVirtual, setHideVirtual] = useState(false);
  const [query, setQuery] = useState("");
  const shown = useMemo(() => (p ? visibleInterfaces(p.data.interfaces, { onlyUp, hideVirtual, query }) : []), [p, onlyUp, hideVirtual, query]);

  if (!p)
    return (
      <Section>
        <EmptyState title="No SNMP data collected yet">Make sure the "SNMP" task targets this device, then run it.</EmptyState>
      </Section>
    );
  const d = p.data;
  const counts = portCounts(d.interfaces);
  const watched = new Set(d.watch_ports.map((w) => w.toLowerCase()));
  const isWatched = (i: SnmpInterface) => [i.name, i.descr, i.alias].some((n) => n && watched.has(n.toLowerCase()));
  const fact = (label: string, value: string | null | undefined) => (
    <div>
      <dt className="text-xs uppercase tracking-wide text-zinc-500">{label}</dt>
      <dd className="text-sm">{value || "–"}</dd>
    </div>
  );

  return (
    <div className="space-y-4">
      <Section title={`SNMP${d.version ? ` v${d.version}` : ""} · updated ${relativeTime(p.collected_at)}`}>
        {!d.available ? (
          <ErrorBox error={d.error ?? "No SNMP response"} />
        ) : (
          <>
            <dl className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
              {fact("Name", d.system.name)}
              {fact("Vendor / model", [d.vendor, d.model].filter(Boolean).join(" ") || null)}
              {fact("OS version", d.os_version)}
              {fact("Platform", d.platform ? PLATFORM_LABELS[d.platform] ?? d.platform : null)}
              {fact("Uptime", formatUptime(d.system.uptime_seconds))}
              {fact("Location", d.system.location)}
              {fact("Contact", d.system.contact)}
              {fact("Ports", `${counts.up} up · ${counts.down} down · ${counts.disabled} disabled`)}
            </dl>
            {d.system.descr && (
              <pre className="mt-3 whitespace-pre-wrap rounded bg-zinc-50 p-2 text-xs text-zinc-600 dark:bg-zinc-900 dark:text-zinc-400" title={d.system.object_id}>
                {d.system.descr}
              </pre>
            )}
          </>
        )}
      </Section>
      {d.available && (
        <Section title={`Interfaces (${d.interfaces.length})`}>
          <div className="mb-3 flex flex-wrap items-center gap-4">
            <Toggle checked={onlyUp} onChange={setOnlyUp} label="Only up" />
            <Toggle checked={hideVirtual} onChange={setHideVirtual} label="Only Ethernet ports" />
            <input className="input w-56 py-1" placeholder="Search name, alias, MAC…" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Search interfaces" />
          </div>
          {d.watch_ports.length > 0 && <p className="help mb-2">Watched ports (must be up): {d.watch_ports.join(", ")}</p>}
          {shown.length === 0 ? (
            <EmptyState title="No interface matches the filter" />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-base">
                <thead>
                  <tr>
                    <th>Port</th>
                    <th>Alias</th>
                    <th>State</th>
                    <th>Speed</th>
                    <th>MTU</th>
                    <th>MAC</th>
                    <th className="text-right">In</th>
                    <th className="text-right">Out</th>
                    <th className="text-right">Errors in / out</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((i) => (
                    <tr key={i.index} data-watched={isWatched(i) || undefined}>
                      <td className="whitespace-nowrap font-mono text-xs" title={i.descr !== i.name ? i.descr : undefined}>
                        {i.name}
                        {isWatched(i) && <span className="ml-1 rounded bg-blue-100 px-1 text-[10px] text-blue-800 dark:bg-blue-900/40 dark:text-blue-300">watched</span>}
                      </td>
                      <td className="text-xs">{i.alias || <span className="text-zinc-400">–</span>}</td>
                      <td>
                        <State i={i} />
                      </td>
                      <td className="text-xs">{formatSpeed(i.speed_mbps)}</td>
                      <td className="text-xs">{i.mtu ?? "–"}</td>
                      <td className="font-mono text-xs">{i.mac ?? "–"}</td>
                      <td className="text-right text-xs">{formatOctets(i.in_octets)}</td>
                      <td className="text-right text-xs">{formatOctets(i.out_octets)}</td>
                      <td className={`text-right text-xs ${(i.in_errors ?? 0) + (i.out_errors ?? 0) > 0 ? "text-red-600 dark:text-red-400" : ""}`}>
                        {i.in_errors ?? "–"} / {i.out_errors ?? "–"}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="help mt-2">Traffic and error counters count since the device's last counter reset (usually its boot).</p>
        </Section>
      )}
    </div>
  );
}
