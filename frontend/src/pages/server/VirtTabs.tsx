import type { ContainersData, LibvirtData, ResultPoint } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { formatBytes, formatKb, formatNumber, relativeTime } from "../../lib/format";
import type { TabProps } from "./ServerDetailPage";

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

function StateBadge({ state, ok = ["running"], bad = ["dead", "crashed", "restarting"] }: { state: string; ok?: string[]; bad?: string[] }) {
  const cls = ok.includes(state)
    ? "bg-emerald-100 text-emerald-800 dark:bg-emerald-900/40 dark:text-emerald-300"
    : bad.includes(state)
      ? "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300"
      : state === "paused"
        ? "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300"
        : "bg-zinc-100 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300";
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${cls}`}>{state}</span>;
}

// ---------------- Containers ----------------
export function ContainersTab({ detail }: TabProps) {
  const p = detail.latest.containers as ResultPoint<ContainersData> | undefined;
  if (!p) return <NoData what="container" />;
  const engines = p.data.engines.filter((e) => e.available);
  if (engines.length === 0)
    return (
      <Section>
        <EmptyState title="Neither Docker nor Podman is installed on this server" />
      </Section>
    );
  return (
    <div className="space-y-4">
      {engines.map((e) => {
        const running = e.containers.filter((c) => c.state === "running").length;
        return (
          <Section key={e.engine} title={`${e.engine === "docker" ? "Docker" : "Podman"}${e.version ? ` ${e.version}` : ""} · ${running} of ${e.containers.length} running · updated ${relativeTime(p.collected_at)}`}>
            {e.error && <ErrorBox error={`${e.engine}: ${e.error}`} />}
            {!e.error && e.containers.length === 0 && <EmptyState title="No containers" />}
            {e.containers.length > 0 && (
              <div className="overflow-x-auto">
                <table className="table-base tabular">
                  <thead>
                    <tr>
                      <th>Container</th>
                      <th>Image</th>
                      <th>State</th>
                      <th>Health</th>
                      <th>Status</th>
                      <th className="text-right">CPU</th>
                      <th className="text-right">Memory</th>
                    </tr>
                  </thead>
                  <tbody>
                    {e.containers.map((c) => (
                      <tr key={c.id || c.name}>
                        <td>
                          <div className="font-medium">{c.name}</div>
                          <div className="font-mono text-xs text-zinc-500">{c.id}</div>
                        </td>
                        <td className="max-w-xs truncate text-xs" title={c.image}>
                          {c.image}
                        </td>
                        <td>
                          <StateBadge state={c.state} />
                          {c.exit_code != null && c.state === "exited" && <span className="ml-1 text-xs text-zinc-500">({c.exit_code})</span>}
                        </td>
                        <td className={`text-xs ${c.health === "unhealthy" ? "font-medium text-red-600 dark:text-red-400" : c.health === "healthy" ? "text-emerald-700 dark:text-emerald-400" : "text-zinc-500"}`}>
                          {c.health ?? "–"}
                        </td>
                        <td className="text-xs text-zinc-500">{c.status}</td>
                        <td className="text-right">{c.cpu_percent == null ? "–" : `${formatNumber(c.cpu_percent, 1)}%`}</td>
                        <td className="text-right text-xs">
                          {c.mem_usage_bytes == null ? "–" : `${formatBytes(c.mem_usage_bytes)}${c.mem_limit_bytes ? ` / ${formatBytes(c.mem_limit_bytes)}` : ""}`}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Section>
        );
      })}
      <p className="help">Without sudo/become only the containers visible to the login user are listed (Docker: docker group; Podman: rootless containers).</p>
    </div>
  );
}

// ---------------- libvirt ----------------
export function VmsTab({ detail, t }: TabProps) {
  const p = detail.latest.libvirt as ResultPoint<LibvirtData> | undefined;
  if (!p) return <NoData what="virtual machine" />;
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="libvirt (virsh) is not installed on this server" />
      </Section>
    );
  const running = d.domains.filter((x) => x.state === "running").length;
  return (
    <div className="space-y-4">
      <Section title={`Virtual machines · ${d.uri}${d.version ? ` · libvirt ${d.version}` : ""} · ${running} of ${d.domains.length} running · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        {!d.error && d.domains.length === 0 && <EmptyState title="No virtual machines" />}
        {d.domains.length > 0 && (
          <div className="overflow-x-auto">
            <table className="table-base tabular">
              <thead>
                <tr>
                  <th>VM</th>
                  <th>State</th>
                  <th className="text-right">vCPUs</th>
                  <th className="text-right">Memory (used / max)</th>
                  <th>Autostart</th>
                  <th>Persistent</th>
                </tr>
              </thead>
              <tbody>
                {d.domains.map((x) => (
                  <tr key={x.name}>
                    <td className="font-medium">{x.name}</td>
                    <td>
                      <StateBadge state={x.state} />
                      {x.autostart && x.state !== "running" && <span className="ml-1 text-xs text-amber-600 dark:text-amber-400">autostart!</span>}
                    </td>
                    <td className="text-right">{x.vcpus ?? "–"}</td>
                    <td className="text-right text-xs">
                      {x.used_memory_kb == null ? "–" : formatKb(x.used_memory_kb)} / {x.max_memory_kb == null ? "–" : formatKb(x.max_memory_kb)}
                    </td>
                    <td className="text-xs">{x.autostart == null ? "–" : x.autostart ? "yes" : "no"}</td>
                    <td className="text-xs">{x.persistent == null ? "–" : x.persistent ? "yes" : "no"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Section>
      {d.pools.length > 0 && (
        <Section title="Storage pools">
          <table className="table-base tabular">
            <thead>
              <tr>
                <th>Pool</th>
                <th>State</th>
                <th className="text-right">Capacity</th>
                <th className="text-right">Allocated</th>
                <th className="text-right">Available</th>
                <th className="w-48">Usage</th>
              </tr>
            </thead>
            <tbody>
              {d.pools.map((x) => {
                const used = x.capacity_bytes && x.allocation_bytes != null ? (x.allocation_bytes * 100) / x.capacity_bytes : null;
                return (
                  <tr key={x.name}>
                    <td className="font-medium">{x.name}</td>
                    <td>
                      <StateBadge state={x.state} bad={["inactive", "inaccessible"]} />
                    </td>
                    <td className="text-right">{x.capacity_bytes == null ? "–" : formatBytes(x.capacity_bytes)}</td>
                    <td className="text-right">{x.allocation_bytes == null ? "–" : formatBytes(x.allocation_bytes)}</td>
                    <td className="text-right">{x.available_bytes == null ? "–" : formatBytes(x.available_bytes)}</td>
                    <td>{used == null ? "–" : <UsageBar percent={used} warn={t.disk_warn} crit={t.disk_crit} />}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </Section>
      )}
      {d.networks.length > 0 && (
        <Section title="Networks">
          <table className="table-base">
            <thead>
              <tr>
                <th>Network</th>
                <th>State</th>
                <th>Bridge</th>
                <th>Autostart</th>
              </tr>
            </thead>
            <tbody>
              {d.networks.map((n) => (
                <tr key={n.name}>
                  <td className="font-medium">{n.name}</td>
                  <td>
                    <StateBadge state={n.active ? "active" : "inactive"} ok={["active"]} bad={n.autostart ? ["inactive"] : []} />
                  </td>
                  <td className="font-mono text-xs">{n.bridge ?? "–"}</td>
                  <td className="text-xs">{n.autostart ? "yes" : "no"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Section>
      )}
    </div>
  );
}
