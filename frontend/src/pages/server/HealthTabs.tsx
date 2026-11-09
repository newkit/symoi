import { useMemo, useState } from "react";
import { CheckCircle2, XCircle } from "lucide-react";
import type { CpuData, DiskData, Filesystem, IoPressureData, MemoryData, NetworkData, ResultPoint } from "../../api/types";
import { HistoryChart, MetricHistory, seriesFrom, useResults, type SeriesDef } from "../../components/MetricHistory";
import type { ChartSeries, Threshold } from "../../components/LineChart";
import { EmptyState, Section, StatTile, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { useSort } from "../../lib/sort";
import { formatKb, formatMs, formatNumber, formatPercent, relativeTime } from "../../lib/format";
import { downsample, type RangeId } from "../../lib/timeRange";
import { levelToStatus, metricLevel, seriesColor } from "../../lib/status";
import type { TabProps } from "./ServerDetailPage";

const pct = (v: number) => `${Number.isInteger(v) ? v : v.toFixed(1)}%`;
const num2 = (v: number) => (Number.isInteger(v) ? String(v) : v.toFixed(2));

function thresholds(warn: number, crit: number): Threshold[] {
  return [
    { value: warn, label: `warn ${warn}`, kind: "warn" },
    { value: crit, label: `crit ${crit}`, kind: "crit" },
  ];
}

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

// ---------------- CPU ----------------
const CPU_PER_CORE: SeriesDef<CpuData>[] = [{ name: "Load5 per core", color: seriesColor(0), get: (d) => (d.cpu_count ? d.load5 / d.cpu_count : null) }];
const CPU_LOAD: SeriesDef<CpuData>[] = [
  { name: "1 min", color: seriesColor(0), get: (d) => d.load1 },
  { name: "5 min", color: seriesColor(1), get: (d) => d.load5 },
  { name: "15 min", color: seriesColor(2), get: (d) => d.load15 },
];
const CPU_PROCS: SeriesDef<CpuData>[] = [{ name: "Running processes", color: seriesColor(0), get: (d) => d.running_procs }];

export function CpuTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.cpu as ResultPoint<CpuData> | undefined;
  if (!p) return <NoData what="CPU" />;
  const d = p.data;
  const perCore = d.cpu_count ? d.load5 / d.cpu_count : null;
  return (
    <div className="space-y-4">
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <StatTile label="Load per core (5 min)" value={formatNumber(perCore)} status={levelToStatus(metricLevel(perCore, t.cpu_load_warn, t.cpu_load_crit))} sub={`updated ${relativeTime(p.collected_at)}`} />
        <StatTile label="Load average" value={`${d.load1.toFixed(2)}`} sub={`1 / 5 / 15 min: ${d.load1.toFixed(2)} / ${d.load5.toFixed(2)} / ${d.load15.toFixed(2)}`} />
        <StatTile label="CPUs" value={d.cpu_count} />
        <StatTile label="Processes" value={`${d.running_procs} / ${d.total_procs}`} sub="running / total" />
      </div>
      <MetricHistory serverId={serverId} kind="cpu" title="Load per core" defs={CPU_PER_CORE} yFormat={num2} thresholds={thresholds(t.cpu_load_warn, t.cpu_load_crit)} refreshKey={p.id} />
      <MetricHistory serverId={serverId} kind="cpu" title="Load average" defs={CPU_LOAD} yFormat={num2} refreshKey={p.id} />
      <MetricHistory serverId={serverId} kind="cpu" title="Running processes" defs={CPU_PROCS} yFormat={num2} refreshKey={p.id} height={160} />
    </div>
  );
}

// ---------------- Memory ----------------
const MEM: SeriesDef<MemoryData>[] = [
  { name: "Memory used", color: seriesColor(0), get: (d) => d.mem_used_percent },
  { name: "Swap used", color: seriesColor(1), get: (d) => (d.swap_total_kb > 0 ? d.swap_used_percent : null) },
];

export function MemoryTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.memory as ResultPoint<MemoryData> | undefined;
  if (!p) return <NoData what="memory" />;
  const d = p.data;
  return (
    <div className="space-y-4">
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <StatTile label="Memory used" value={formatPercent(d.mem_used_percent)} status={levelToStatus(metricLevel(d.mem_used_percent, t.memory_warn, t.memory_crit))} sub={`updated ${relativeTime(p.collected_at)}`} />
        <StatTile label="Total / available" value={formatKb(d.mem_total_kb)} sub={`${formatKb(d.mem_available_kb)} available`} />
        <StatTile label="Swap used" value={d.swap_total_kb > 0 ? formatPercent(d.swap_used_percent) : "no swap"} sub={d.swap_total_kb > 0 ? `${formatKb(d.swap_total_kb - d.swap_free_kb)} of ${formatKb(d.swap_total_kb)}` : undefined} />
        <div className="card flex flex-col justify-center gap-2 p-3">
          <div className="text-xs font-medium text-zinc-500">Memory</div>
          <UsageBar percent={d.mem_used_percent} warn={t.memory_warn} crit={t.memory_crit} />
          <div className="text-xs font-medium text-zinc-500">Swap</div>
          <UsageBar percent={d.swap_total_kb > 0 ? d.swap_used_percent : null} warn={101} crit={101} />
        </div>
      </div>
      <MetricHistory serverId={serverId} kind="memory" title="Memory & swap usage" defs={MEM} yMax={100} yFormat={pct} thresholds={thresholds(t.memory_warn, t.memory_crit)} refreshKey={p.id} />
    </div>
  );
}

// ---------------- IO pressure ----------------
const IO_SOME: SeriesDef<IoPressureData>[] = [
  { name: "avg10", color: seriesColor(0), get: (d) => d.some?.avg10 },
  { name: "avg60", color: seriesColor(1), get: (d) => d.some?.avg60 },
  { name: "avg300", color: seriesColor(2), get: (d) => d.some?.avg300 },
];
const IO_FULL: SeriesDef<IoPressureData>[] = [
  { name: "avg10", color: seriesColor(0), get: (d) => d.full?.avg10 },
  { name: "avg60", color: seriesColor(1), get: (d) => d.full?.avg60 },
  { name: "avg300", color: seriesColor(2), get: (d) => d.full?.avg300 },
];
const IO_IOWAIT: SeriesDef<IoPressureData>[] = [{ name: "iowait", color: seriesColor(0), get: (d) => d.iowait_pct }];

/** Interface the server provides (rows collected before 0.0.16 have none). */
export const IO_METHOD_LABELS: Record<string, string> = {
  psi: "PSI",
  iowait: "iowait + diskstats",
  diskstats: "diskstats",
};

/** One utilization series per whole disk seen in the collected history. */
function deviceSeries(points: ResultPoint<IoPressureData>[]): ChartSeries[] {
  const names = [...new Set(points.flatMap((p) => (p.data.devices ?? []).map((x) => x.name)))].sort();
  return seriesFrom(points, names.map((n, i) => ({
    name: n,
    color: seriesColor(i),
    get: (d: IoPressureData) => d.devices?.find((x) => x.name === n)?.util_pct ?? null,
  })));
}

export function IoTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.io_pressure as ResultPoint<IoPressureData> | undefined;
  const [range, setRange] = useState<RangeId>("24h");
  const res = useResults<IoPressureData>(serverId, "io_pressure", range, p?.id);
  const disks = useMemo(() => deviceSeries(res.data?.points ?? []), [res.data]);
  if (!p) return <NoData what="IO pressure" />;
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="No IO pressure interface available on this server">
          The server exposes neither /proc/pressure/io (PSI, Linux 4.20+ with CONFIG_PSI), /proc/stat nor /proc/diskstats.
        </EmptyState>
      </Section>
    );
  // rows written before 0.0.16 carry no method but PSI data – treat as PSI
  const psi = d.some != null;
  return (
    <div className="space-y-4">
      {psi ? (
        <>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <StatTile label="some avg60" value={formatPercent(d.some?.avg60)} status={levelToStatus(metricLevel(d.some?.avg60, t.io_pressure_warn, t.io_pressure_crit))} sub={`updated ${relativeTime(p.collected_at)}`} />
            <StatTile label="some avg10 / avg300" value={formatPercent(d.some?.avg10)} sub={`avg300 ${formatPercent(d.some?.avg300)}`} />
            <StatTile label="full avg60" value={formatPercent(d.full?.avg60)} sub={`avg10 ${formatPercent(d.full?.avg10)} · avg300 ${formatPercent(d.full?.avg300)}`} />
            <StatTile label="Total stall time" value={formatMs(d.some ? d.some.total / 1000 : null)} sub="some (cumulative)" />
          </div>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Share of time in which at least one task (<em>some</em>) or all non-idle tasks (<em>full</em>) were stalled waiting for IO.
          </p>
          <MetricHistory serverId={serverId} kind="io_pressure" title="IO pressure – some" defs={IO_SOME} yFormat={pct} thresholds={thresholds(t.io_pressure_warn, t.io_pressure_crit)} refreshKey={p.id} />
          <MetricHistory serverId={serverId} kind="io_pressure" title="IO pressure – full" defs={IO_FULL} yFormat={pct} refreshKey={p.id} />
        </>
      ) : (
        <>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <StatTile label="iowait" value={formatPercent(d.iowait_pct)} status={levelToStatus(metricLevel(d.iowait_pct, t.io_pressure_warn, t.io_pressure_crit))} sub={`updated ${relativeTime(p.collected_at)}`} />
            <StatTile label="Busiest disk" value={formatPercent(d.devices?.[0]?.util_pct)} sub={d.devices?.[0] ? `${d.devices[0].name} busy` : "no disks reported"} />
            <StatTile label="Disks" value={d.devices?.length ?? 0} sub="whole disks" />
          </div>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            This kernel does not expose /proc/pressure/io (PSI), so values are sampled over one second instead: share of CPU time spent waiting for IO (/proc/stat) and per-disk utilization (/proc/diskstats).
          </p>
          {d.iowait_pct != null && (
            <MetricHistory serverId={serverId} kind="io_pressure" title="IO wait – share of CPU time" defs={IO_IOWAIT} yMax={100} yFormat={pct} thresholds={thresholds(t.io_pressure_warn, t.io_pressure_crit)} refreshKey={p.id} />
          )}
          {disks.length > 0 && (
            <HistoryChart
              title="Disk utilization"
              series={disks}
              range={range}
              onRangeChange={setRange}
              xDomain={res.data ? [res.data.since, res.data.until] : undefined}
              loading={res.refreshing}
              error={res.error}
              onRetry={res.reload}
              yMax={100}
              yFormat={pct}
            />
          )}
        </>
      )}
    </div>
  );
}

// ---------------- Disk ----------------
const NO_FS: Filesystem[] = [];
export function DiskTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.disk as ResultPoint<DiskData> | undefined;
  const [range, setRange] = useState<RangeId>("24h");
  const [mount, setMount] = useState<string>("__max");
  const res = useResults<DiskData>(serverId, "disk", range, p?.id);

  const series: ChartSeries[] = useMemo(() => {
    const pts = res.data?.points ?? [];
    if (mount === "__max") {
      return seriesFrom(pts, [{ name: "Max usage", color: seriesColor(0), get: (d) => (d.filesystems.length ? Math.max(...d.filesystems.map((f) => f.used_percent)) : null) }]);
    }
    return seriesFrom(pts, [{ name: mount, color: seriesColor(0), get: (d) => d.filesystems.find((f) => f.mount === mount)?.used_percent ?? null }]);
  }, [res.data, mount]);
  const [fss, sort] = useSort(
    p?.data.filesystems ?? NO_FS,
    { mount: (f) => f.mount, device: (f) => f.device, fstype: (f) => f.fstype, size: (f) => f.size_kb, used: (f) => f.used_kb, avail: (f) => f.available_kb, pct: (f) => f.used_percent },
    { key: "mount", dir: "asc" },
  );

  if (!p) return <NoData what="disk" />;
  return (
    <div className="space-y-4">
      <Section title={`Filesystems · updated ${relativeTime(p.collected_at)}`}>
        <div className="overflow-x-auto">
          <table className="table-base tabular">
            <thead>
              <tr>
                <SortTh sort={sort} k="mount">Mount</SortTh>
                <SortTh sort={sort} k="device">Device</SortTh>
                <SortTh sort={sort} k="fstype">Type</SortTh>
                <SortTh sort={sort} k="size" numeric>Size</SortTh>
                <SortTh sort={sort} k="used" numeric>Used</SortTh>
                <SortTh sort={sort} k="avail" numeric>Available</SortTh>
                <SortTh sort={sort} k="pct" defaultDir="desc" className="w-56">Usage</SortTh>
              </tr>
            </thead>
            <tbody>
              {fss.map((f) => (
                <tr
                  key={f.mount}
                  className={`cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50 ${mount === f.mount ? "bg-blue-50 dark:bg-blue-950/30" : ""}`}
                  onClick={() => setMount(mount === f.mount ? "__max" : f.mount)}
                  title="Show history for this filesystem"
                >
                  <td className="font-medium">{f.mount}</td>
                  <td className="text-zinc-500">{f.device}</td>
                  <td className="text-zinc-500">{f.fstype}</td>
                  <td className="text-right">{formatKb(f.size_kb)}</td>
                  <td className="text-right">{formatKb(f.used_kb)}</td>
                  <td className="text-right">{formatKb(f.available_kb)}</td>
                  <td>
                    <UsageBar percent={f.used_percent} warn={t.disk_warn} crit={t.disk_crit} />
                  </td>
                </tr>
              ))}
              {fss.length === 0 && (
                <tr>
                  <td colSpan={7} className="text-center text-zinc-500">
                    No filesystems reported
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        <p className="help">Click a filesystem to see its usage history.</p>
      </Section>
      <HistoryChart
        title={mount === "__max" ? "Max filesystem usage" : `Usage of ${mount}`}
        series={series}
        range={range}
        onRangeChange={setRange}
        xDomain={res.data ? [res.data.since, res.data.until] : undefined}
        loading={res.refreshing}
        error={res.error}
        onRetry={res.reload}
        yMax={100}
        yFormat={pct}
        thresholds={thresholds(t.disk_warn, t.disk_crit)}
        extra={
          <select className="input w-auto py-0.5 text-xs" value={mount} onChange={(e) => setMount(e.target.value)} aria-label="Filesystem">
            <option value="__max">All (max)</option>
            {fss.map((f) => (
              <option key={f.mount} value={f.mount}>
                {f.mount}
              </option>
            ))}
          </select>
        }
      />
    </div>
  );
}

// ---------------- Network ----------------
export function NetworkTab({ serverId, detail }: TabProps) {
  const p = detail.latest.network as ResultPoint<NetworkData> | undefined;
  const [range, setRange] = useState<RangeId>("24h");
  const res = useResults<NetworkData>(serverId, "network", range, p?.id);

  // Several network tasks may probe different targets: group by target.
  const { latestByTarget, loss, rtt } = useMemo(() => {
    const pts = res.data?.points ?? [];
    const byTarget = new Map<string, ResultPoint<NetworkData>[]>();
    for (const x of pts) {
      const key = x.data.target + (x.data.port ? `:${x.data.port}` : "");
      if (!byTarget.has(key)) byTarget.set(key, []);
      byTarget.get(key)!.push(x);
    }
    const latestByTarget = new Map<string, ResultPoint<NetworkData>>();
    if (p) latestByTarget.set(p.data.target + (p.data.port ? `:${p.data.port}` : ""), p);
    for (const [k, list] of byTarget) {
      const last = list[list.length - 1];
      const cur = latestByTarget.get(k);
      if (!cur || Date.parse(cur.collected_at) < Date.parse(last.collected_at)) latestByTarget.set(k, last);
    }
    const keys = [...byTarget.keys()].sort();
    const mk = (get: (d: NetworkData) => number | null): ChartSeries[] =>
      keys.map((k, i) => ({
        name: k,
        color: seriesColor(i),
        points: downsample(
          byTarget.get(k)!.map((x) => ({ t: Date.parse(x.collected_at), v: get(x.data) })),
          400,
        ),
      }));
    return {
      latestByTarget,
      loss: mk((d) => d.packet_loss_percent),
      rtt: mk((d) => d.rtt_avg_ms),
    };
  }, [res.data, p]);

  if (!p) return <NoData what="network" />;
  const xDomain: [number, number] | undefined = res.data ? [res.data.since, res.data.until] : undefined;
  const ok = (b: boolean | null) =>
    b === null ? (
      <span className="text-zinc-400">–</span>
    ) : b ? (
      <span className="inline-flex items-center gap-1 text-green-700 dark:text-green-400">
        <CheckCircle2 className="size-4" /> yes
      </span>
    ) : (
      <span className="inline-flex items-center gap-1 text-red-700 dark:text-red-400">
        <XCircle className="size-4" /> no
      </span>
    );

  return (
    <div className="space-y-4">
      <Section title="Connectivity targets">
        <div className="overflow-x-auto">
          <table className="table-base tabular">
            <thead>
              <tr>
                <th>Target</th>
                <th>Reachable</th>
                <th className="text-right">Packets</th>
                <th className="text-right">Loss</th>
                <th className="text-right">RTT avg</th>
                <th>Port</th>
                <th>Checked</th>
              </tr>
            </thead>
            <tbody>
              {[...latestByTarget.entries()].map(([k, x]) => (
                <tr key={k}>
                  <td className="font-medium">{x.data.target}</td>
                  <td>{ok(x.data.reachable)}</td>
                  <td className="text-right">
                    {x.data.received}/{x.data.transmitted}
                  </td>
                  <td className="text-right">{formatPercent(x.data.packet_loss_percent, 0)}</td>
                  <td className="text-right">{formatMs(x.data.rtt_avg_ms)}</td>
                  <td>
                    {x.data.port ? (
                      <span className="inline-flex items-center gap-2">
                        {x.data.port} {ok(x.data.port_open)}
                      </span>
                    ) : (
                      <span className="text-zinc-400">–</span>
                    )}
                  </td>
                  <td className="text-zinc-500">{relativeTime(x.collected_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Section>
      <HistoryChart title="Packet loss" series={loss} range={range} onRangeChange={setRange} xDomain={xDomain} loading={res.refreshing} error={res.error} onRetry={res.reload} yMax={100} yFormat={pct} height={180} />
      <HistoryChart title="Round-trip time" series={rtt} range={range} onRangeChange={setRange} xDomain={xDomain} loading={res.refreshing} error={res.error} onRetry={res.reload} yFormat={(v) => `${num2(v)} ms`} />
    </div>
  );
}
