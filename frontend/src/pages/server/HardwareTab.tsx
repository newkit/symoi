import { useState } from "react";
import type { CliPort, NetInfoData, ResultPoint } from "../../api/types";
import { EmptyState, ErrorBox, Section, Toggle } from "../../components/ui";
import { relativeTime } from "../../lib/format";
import { modelLabel, okSummary, portCountsCli, portState } from "../../lib/hardware";
import { PLATFORM_LABELS, formatUptime } from "../../lib/snmp";
import type { TabProps } from "./ServerDetailPage";

const OK = "bg-green-100 text-green-800 dark:bg-green-900/40 dark:text-green-300";
const BAD = "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300";
const GREY = "bg-zinc-100 text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400";

function Badge({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${ok ? OK : BAD}`}>{children}</span>;
}

function PortBadge({ p }: { p: CliPort }) {
  const s = portState(p);
  const cls = s === "up" ? OK : s === "error" ? BAD : GREY;
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${cls}`}>{s === "up" ? "up" : p.status}</span>;
}

export function HardwareTab({ detail }: TabProps) {
  const p = detail.latest.net_info as ResultPoint<NetInfoData> | undefined;
  const [onlyUp, setOnlyUp] = useState(false);
  if (!p)
    return (
      <Section>
        <EmptyState title="No hardware data collected yet">
          Make sure the "Switch hardware and firmware (SSH)" task targets this switch and the switch has SSH access, then run it.
        </EmptyState>
      </Section>
    );
  const d = p.data;
  const fact = (label: string, value: string | null | undefined) => (
    <div>
      <dt className="text-xs uppercase tracking-wide text-zinc-500">{label}</dt>
      <dd className="text-sm">{value || "–"}</dd>
    </div>
  );
  const sum = (label: string, items: { ok: boolean }[]) => {
    const s = okSummary(items);
    return (
      <div>
        <dt className="text-xs uppercase tracking-wide text-zinc-500">{label}</dt>
        <dd className="text-sm">{s ? <Badge ok={s.ok}>{s.text}</Badge> : "–"}</dd>
      </div>
    );
  };
  const counts = portCountsCli(d.ports);
  const ports = onlyUp ? d.ports.filter((x) => portState(x) === "up") : d.ports;
  return (
    <div className="space-y-4">
      <Section title={`Switch (CLI over SSH) · updated ${relativeTime(p.collected_at)}`}>
        {!d.available ? (
          <ErrorBox error={d.error ?? "No data"} />
        ) : (
          <dl className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            {fact("Model", modelLabel(d))}
            {fact("OS version", d.os_version ? `${d.platform ? PLATFORM_LABELS[d.platform]?.split(" (")[0] ?? d.platform : ""} ${d.os_version}`.trim() : null)}
            {fact("Device name", d.device_name)}
            {fact("Uptime", formatUptime(d.uptime_seconds))}
            {fact("Machine type / serial", [d.mtm, d.serial].filter(Boolean).join(" · ") || null)}
            {fact("CPU / memory", [d.cpu, d.memory_mb ? `${d.memory_mb} MB` : null].filter(Boolean).join(" · ") || null)}
            {fact("Last reset", d.last_reset)}
            {fact("Ports", d.ports.length ? `${counts.up} up · ${counts.down} down · ${counts.disabled} disabled${counts.error ? ` · ${counts.error} error` : ""}` : null)}
            {sum("Power supplies", d.power_supplies)}
            {sum("Fans", d.fans)}
            {sum("Temperatures", d.temperatures)}
          </dl>
        )}
      </Section>
      {d.available && (
        <div className="grid gap-4 lg:grid-cols-3">
          <Section title="Power supplies">
            <table className="table-base">
              <tbody>
                {d.power_supplies.map((x) => (
                  <tr key={x.id}>
                    <td className="text-xs">
                      {x.name}
                      <div className="text-[11px] text-zinc-500">{[x.manufacturer, x.model].filter(Boolean).join(" ")}</div>
                    </td>
                    <td className="text-right">
                      <Badge ok={x.ok}>{x.state}</Badge>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Section>
          <Section title="Fans">
            <table className="table-base">
              <tbody>
                {d.fans.map((x) => (
                  <tr key={`${x.module}|${x.id}`}>
                    <td className="text-xs">
                      {x.name}
                      <div className="text-[11px] text-zinc-500">{x.airflow}</div>
                    </td>
                    <td className="text-right text-xs">
                      <Badge ok={x.ok}>{x.rpm != null ? `${x.rpm} RPM` : "–"}</Badge>
                      {x.speed_pct != null && <span className="ml-1 text-zinc-500">{x.speed_pct}%</span>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Section>
          <Section title="Temperatures">
            <table className="table-base">
              <tbody>
                {d.temperatures.map((x) => (
                  <tr key={x.id}>
                    <td className="text-xs">{x.name}</td>
                    <td className="text-right text-xs">
                      <Badge ok={x.ok}>{x.celsius != null ? `${x.celsius} °C` : x.state}</Badge>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Section>
        </div>
      )}
      {d.available && d.ports.length > 0 && (
        <Section title={`Ports (${d.ports.length})`}>
          <div className="mb-3">
            <Toggle checked={onlyUp} onChange={setOnlyUp} label="Only up" />
          </div>
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead>
                <tr>
                  <th>Port</th>
                  <th>Description</th>
                  <th>State</th>
                  <th>VLAN</th>
                  <th>Duplex</th>
                  <th>Speed</th>
                </tr>
              </thead>
              <tbody>
                {ports.map((x) => (
                  <tr key={x.port}>
                    <td className="whitespace-nowrap font-mono text-xs">{x.port}</td>
                    <td className="text-xs">{x.name || <span className="text-zinc-400">–</span>}</td>
                    <td>
                      <PortBadge p={x} />
                    </td>
                    <td className="text-xs">{x.vlan}</td>
                    <td className="text-xs">{x.duplex}</td>
                    <td className="text-xs">{x.speed}</td>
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
