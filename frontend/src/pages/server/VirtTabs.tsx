import type { Container, ContainersData, LibvirtData, ResultPoint, Settings, VmDomain, VmNetwork, VmPool } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { useSort } from "../../lib/sort";
import { formatBytes, formatKb, formatNumber, relativeTime } from "../../lib/format";
import type { TabProps } from "./ServerDetailPage";

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

export function StateBadge({ state, ok = ["running"], bad = ["dead", "crashed", "restarting"] }: { state: string; ok?: string[]; bad?: string[] }) {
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
              <ContainerTable containers={e.containers} />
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
          <DomainTable domains={d.domains} />
        )}
      </Section>
      {d.pools.length > 0 && (
        <Section title="Storage pools">
          <PoolTable pools={d.pools} t={t} />
        </Section>
      )}
      {d.networks.length > 0 && (
        <Section title="Networks">
          <NetworkTable networks={d.networks} />
        </Section>
      )}
    </div>
  );
}

const yesNo = (v: boolean | null) => (v == null ? "–" : v ? "yes" : "no");

function ContainerTable({ containers }: { containers: Container[] }) {
  const [rows, sort] = useSort(
    containers,
    {
      name: (c) => c.name, image: (c) => c.image, state: (c) => c.state, health: (c) => c.health, status: (c) => c.status,
      cpu: (c) => c.cpu_percent, mem: (c) => c.mem_usage_bytes,
    },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Container</SortTh>
            <SortTh sort={sort} k="image">Image</SortTh>
            <SortTh sort={sort} k="state">State</SortTh>
            <SortTh sort={sort} k="health">Health</SortTh>
            <SortTh sort={sort} k="status">Status</SortTh>
            <SortTh sort={sort} k="cpu" numeric>CPU</SortTh>
            <SortTh sort={sort} k="mem" numeric>Memory</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((c) => (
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
  );
}

function DomainTable({ domains }: { domains: VmDomain[] }) {
  const [rows, sort] = useSort(
    domains,
    { name: (x) => x.name, state: (x) => x.state, vcpus: (x) => x.vcpus, mem: (x) => x.max_memory_kb, autostart: (x) => x.autostart, persistent: (x) => x.persistent },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">VM</SortTh>
            <SortTh sort={sort} k="state">State</SortTh>
            <SortTh sort={sort} k="vcpus" numeric>vCPUs</SortTh>
            <SortTh sort={sort} k="mem" numeric>Memory (used / max)</SortTh>
            <SortTh sort={sort} k="autostart">Autostart</SortTh>
            <SortTh sort={sort} k="persistent">Persistent</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((x) => (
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
              <td className="text-xs">{yesNo(x.autostart)}</td>
              <td className="text-xs">{yesNo(x.persistent)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

const poolUsage = (x: VmPool) => (x.capacity_bytes && x.allocation_bytes != null ? (x.allocation_bytes * 100) / x.capacity_bytes : null);

function PoolTable({ pools, t }: { pools: VmPool[]; t: Settings }) {
  const [rows, sort] = useSort(
    pools,
    { name: (x) => x.name, state: (x) => x.state, cap: (x) => x.capacity_bytes, alloc: (x) => x.allocation_bytes, avail: (x) => x.available_bytes, pct: poolUsage },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Pool</SortTh>
            <SortTh sort={sort} k="state">State</SortTh>
            <SortTh sort={sort} k="cap" numeric>Capacity</SortTh>
            <SortTh sort={sort} k="alloc" numeric>Allocated</SortTh>
            <SortTh sort={sort} k="avail" numeric>Available</SortTh>
            <SortTh sort={sort} k="pct" defaultDir="desc" className="w-48">Usage</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((x) => {
            const used = poolUsage(x);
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
    </div>
  );
}

function NetworkTable({ networks }: { networks: VmNetwork[] }) {
  const [rows, sort] = useSort(networks, { name: (n) => n.name, state: (n) => n.active, bridge: (n) => n.bridge, autostart: (n) => n.autostart }, { key: "name", dir: "asc" });
  return (
    <table className="table-base">
      <thead>
        <tr>
          <SortTh sort={sort} k="name">Network</SortTh>
          <SortTh sort={sort} k="state">State</SortTh>
          <SortTh sort={sort} k="bridge">Bridge</SortTh>
          <SortTh sort={sort} k="autostart">Autostart</SortTh>
        </tr>
      </thead>
      <tbody>
        {rows.map((n) => (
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
  );
}
