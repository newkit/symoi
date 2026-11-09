import type { LvmData, LvmLv, LvmPv, LvmVg, LxcContainer, LxcData, ResultPoint, Settings } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { formatBytes, formatDuration, relativeTime } from "../../lib/format";
import { useSort } from "../../lib/sort";
import type { TabProps } from "./ServerDetailPage";
import { StateBadge } from "./VirtTabs";

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

const usedPct = (size: number | null, free: number | null) => (size ? ((size - (free ?? 0)) * 100) / size : null);
const bad = "font-medium text-red-600 dark:text-red-400";
const warnCls = "font-medium text-amber-600 dark:text-amber-400";

// ---------------- LVM ----------------
export function LvmTab({ detail, t }: TabProps) {
  const p = detail.latest.lvm as ResultPoint<LvmData> | undefined;
  if (!p) return <NoData what="LVM" />;
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="LVM (lvm2) is not installed on this server" />
      </Section>
    );
  return (
    <div className="space-y-4">
      <Section title={`Volume groups (${d.vgs.length})${d.version ? ` · LVM ${d.version}` : ""} · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        {!d.error && d.vgs.length === 0 ? <EmptyState title="No volume groups" /> : d.vgs.length > 0 && <VgTable vgs={d.vgs} />}
      </Section>
      {d.lvs.length > 0 && (
        <Section title={`Logical volumes (${d.lvs.length})`}>
          <LvTable lvs={d.lvs} t={t} />
          <p className="help">Usage: data (and metadata) of thin pools, data of thin volumes, copy-on-write space of snapshots.</p>
        </Section>
      )}
      {d.pvs.length > 0 && (
        <Section title={`Physical volumes (${d.pvs.length})`}>
          <PvTable pvs={d.pvs} />
        </Section>
      )}
    </div>
  );
}

function VgTable({ vgs }: { vgs: LvmVg[] }) {
  const [rows, sort] = useSort(
    vgs,
    { name: (v) => v.name, size: (v) => v.size_bytes, free: (v) => v.free_bytes, pvs: (v) => v.pv_count, lvs: (v) => v.lv_count, pct: (v) => usedPct(v.size_bytes, v.free_bytes) },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Volume group</SortTh>
            <SortTh sort={sort} k="size" numeric>Size</SortTh>
            <SortTh sort={sort} k="free" numeric>Free</SortTh>
            <SortTh sort={sort} k="pvs" numeric>PVs</SortTh>
            <SortTh sort={sort} k="lvs" numeric>LVs</SortTh>
            <SortTh sort={sort} k="pct" defaultDir="desc" className="w-48">Allocated</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((v) => (
            <tr key={v.name}>
              <td>
                <span className="font-medium">{v.name}</span>
                {v.partial && <span className={`ml-2 text-xs ${bad}`}>partial – PV missing</span>}
                {v.exported && <span className="ml-2 text-xs text-zinc-500">exported</span>}
              </td>
              <td className="text-right">{formatBytes(v.size_bytes)}</td>
              <td className="text-right">{formatBytes(v.free_bytes)}</td>
              <td className="text-right">{v.pv_count}</td>
              <td className="text-right">
                {v.lv_count}
                {v.snap_count > 0 && <span className="text-xs text-zinc-500"> ({v.snap_count} snap)</span>}
              </td>
              {/* a fully allocated VG is normal – no thresholds */}
              <td>
                <UsageBar percent={usedPct(v.size_bytes, v.free_bytes)} warn={101} crit={101} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

const lvUsage = (l: LvmLv) => (l.data_percent == null && l.metadata_percent == null ? null : Math.max(l.data_percent ?? 0, l.metadata_percent ?? 0));

function LvTable({ lvs, t }: { lvs: LvmLv[]; t: Settings }) {
  const [rows, sort] = useSort(
    lvs,
    { name: (l) => `${l.vg}/${l.name}`, type: (l) => l.type, size: (l) => l.size_bytes, state: (l) => l.state, health: (l) => l.health, usage: lvUsage },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Logical volume</SortTh>
            <SortTh sort={sort} k="type">Type</SortTh>
            <SortTh sort={sort} k="size" numeric>Size</SortTh>
            <SortTh sort={sort} k="state">State</SortTh>
            <SortTh sort={sort} k="health">Health</SortTh>
            <SortTh sort={sort} k="usage" defaultDir="desc" className="w-56">Usage</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((l) => (
            <tr key={`${l.vg}/${l.name}`}>
              <td>
                <span className="text-zinc-500">{l.vg}/</span>
                <span className="font-medium">{l.name}</span>
                {l.pool && <div className="text-xs text-zinc-500">in pool {l.pool}</div>}
                {l.origin && <div className="text-xs text-zinc-500">snapshot of {l.origin}</div>}
              </td>
              <td className="text-xs">{l.type === l.segtype || l.type === "linear" ? l.segtype || l.type : `${l.type} (${l.segtype})`}</td>
              <td className="text-right">{formatBytes(l.size_bytes)}</td>
              <td>
                <StateBadge state={l.state} ok={["active"]} bad={["invalid snapshot", "invalid suspended snapshot", "snapshot merge failed", "suspended"]} />
              </td>
              <td className={`text-xs ${l.health == null || l.health === "writemostly" ? "text-zinc-500" : ["partial", "failed", "needs repair", "data space out"].includes(l.health) ? bad : warnCls}`}>
                {l.health ?? "ok"}
              </td>
              <td>
                {l.data_percent == null && l.metadata_percent == null ? (
                  "–"
                ) : (
                  <div className="space-y-0.5">
                    {l.data_percent != null && (
                      <div title="data">
                        <UsageBar percent={l.data_percent} warn={l.type === "thin" ? 101 : t.disk_warn} crit={l.type === "thin" ? 101 : t.disk_crit} />
                      </div>
                    )}
                    {l.metadata_percent != null && (
                      <div className="flex items-center gap-1" title="metadata">
                        <span className="w-8 text-[10px] uppercase text-zinc-400">meta</span>
                        <div className="flex-1">
                          <UsageBar percent={l.metadata_percent} warn={t.disk_warn} crit={t.disk_crit} />
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PvTable({ pvs }: { pvs: LvmPv[] }) {
  const [rows, sort] = useSort(
    pvs,
    { name: (p) => p.name, vg: (p) => p.vg, size: (p) => p.size_bytes, free: (p) => p.free_bytes, pct: (p) => usedPct(p.size_bytes, p.free_bytes) },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Physical volume</SortTh>
            <SortTh sort={sort} k="vg">Volume group</SortTh>
            <SortTh sort={sort} k="size" numeric>Size</SortTh>
            <SortTh sort={sort} k="free" numeric>Free</SortTh>
            <SortTh sort={sort} k="pct" defaultDir="desc" className="w-48">Allocated</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((p, i) => (
            <tr key={`${p.name}-${i}`}>
              <td>
                <span className="font-mono text-xs">{p.name}</span>
                {p.missing && <span className={`ml-2 text-xs ${bad}`}>missing</span>}
              </td>
              <td>{p.vg || <span className="text-zinc-400">unused</span>}</td>
              <td className="text-right">{formatBytes(p.size_bytes)}</td>
              <td className="text-right">{formatBytes(p.free_bytes)}</td>
              <td>
                <UsageBar percent={usedPct(p.size_bytes, p.free_bytes)} warn={101} crit={101} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

// ---------------- LXC ----------------
const MANAGER_LABEL: Record<string, string> = { lxc: "LXC", lxd: "LXD", incus: "Incus" };

export function LxcTab({ detail }: TabProps) {
  const p = detail.latest.lxc as ResultPoint<LxcData> | undefined;
  if (!p) return <NoData what="LXC" />;
  const managers = p.data.managers.filter((m) => m.available);
  if (managers.length === 0)
    return (
      <Section>
        <EmptyState title="Neither LXC, LXD nor Incus is installed on this server" />
      </Section>
    );
  return (
    <div className="space-y-4">
      {managers.map((m) => {
        const running = m.containers.filter((c) => c.state === "running").length;
        return (
          <Section key={m.manager} title={`${MANAGER_LABEL[m.manager] ?? m.manager}${m.version ? ` ${m.version}` : ""} · ${running} of ${m.containers.length} running · updated ${relativeTime(p.collected_at)}`}>
            {m.error && <ErrorBox error={`${MANAGER_LABEL[m.manager] ?? m.manager}: ${m.error}`} />}
            {!m.error && m.containers.length === 0 && <EmptyState title="No containers" />}
            {m.containers.length > 0 && <LxcTable containers={m.containers} />}
          </Section>
        );
      })}
      <p className="help">Without sudo/become only the containers visible to the login user are listed (classic LXC: unprivileged containers; LXD/Incus: members of the lxd/incus group).</p>
    </div>
  );
}

function LxcTable({ containers }: { containers: LxcContainer[] }) {
  const [rows, sort] = useSort(
    containers,
    { name: (c) => c.name, type: (c) => c.type, state: (c) => c.state, autostart: (c) => c.autostart, ip: (c) => c.ipv4[0], mem: (c) => c.memory_bytes, cpu: (c) => c.cpu_seconds },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Name</SortTh>
            <SortTh sort={sort} k="type">Type</SortTh>
            <SortTh sort={sort} k="state">State</SortTh>
            <SortTh sort={sort} k="autostart">Autostart</SortTh>
            <SortTh sort={sort} k="ip">IPv4</SortTh>
            <SortTh sort={sort} k="mem" numeric>Memory</SortTh>
            <SortTh sort={sort} k="cpu" numeric>CPU time</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((c) => (
            <tr key={c.name}>
              <td className="font-medium">{c.name}</td>
              <td className="text-xs">{c.type === "vm" ? "VM" : "container"}</td>
              <td>
                <StateBadge state={c.state} bad={["error", "aborting"]} />
                {c.autostart && c.state !== "running" && <span className="ml-1 text-xs text-amber-600 dark:text-amber-400">autostart!</span>}
              </td>
              <td className="text-xs">{c.autostart ? "yes" : "no"}</td>
              <td className="font-mono text-xs">{c.ipv4.length ? c.ipv4.join(", ") : "–"}</td>
              <td className="text-right">{formatBytes(c.memory_bytes)}</td>
              <td className="text-right">{c.cpu_seconds == null ? "–" : formatDuration(Math.round(c.cpu_seconds))}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
