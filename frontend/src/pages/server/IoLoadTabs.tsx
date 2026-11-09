import { useMemo, useState } from "react";
import type { DiskIoData, DiskIoDevice, NetIoData, NetIoInterface, ResultPoint } from "../../api/types";
import { HistoryChart, seriesFrom, useResults } from "../../components/MetricHistory";
import type { Threshold } from "../../components/LineChart";
import { EmptyState, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { useSort } from "../../lib/sort";
import { formatBytes, formatNumber, relativeTime } from "../../lib/format";
import type { RangeId } from "../../lib/timeRange";
import { seriesColor } from "../../lib/status";
import type { TabProps } from "./ServerDetailPage";

const ALL = "__all";
const NO_DEVICES: DiskIoDevice[] = [];
const NO_IFACES: NetIoInterface[] = [];
const rate = (v: number) => `${formatBytes(v)}/s`;
const pct = (v: number) => `${Number.isInteger(v) ? v : v.toFixed(1)}%`;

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

const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);
const maxOrNull = (xs: number[]) => (xs.length ? Math.max(...xs) : null);

// ---------------- Disk IO ----------------
export function DiskIoTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.disk_io as ResultPoint<DiskIoData> | undefined;
  const [range, setRange] = useState<RangeId>("24h");
  const [dev, setDev] = useState<string>(ALL);
  const res = useResults<DiskIoData>(serverId, "disk_io", range, p?.id);

  const pick = (d: DiskIoData) => (dev === ALL ? d.devices : d.devices.filter((x) => x.name === dev));
  const util = useMemo(
    () => seriesFrom(res.data?.points ?? [], [{ name: dev === ALL ? "Busiest disk" : dev, color: seriesColor(0), get: (d: DiskIoData) => maxOrNull(pick(d).map((x) => x.utilization_percent)) }]),
    [res.data, dev],
  );
  const throughput = useMemo(
    () =>
      seriesFrom(res.data?.points ?? [], [
        { name: "Read", color: seriesColor(0), get: (d: DiskIoData) => (pick(d).length ? sum(pick(d).map((x) => x.read_bytes_per_sec)) : null) },
        { name: "Write", color: seriesColor(1), get: (d: DiskIoData) => (pick(d).length ? sum(pick(d).map((x) => x.write_bytes_per_sec)) : null) },
      ]),
    [res.data, dev],
  );

  const [devices, sort] = useSort(
    p?.data.devices ?? NO_DEVICES,
    {
      name: (d) => d.name, read: (d) => d.read_bytes_per_sec, write: (d) => d.write_bytes_per_sec, riops: (d) => d.read_iops,
      wiops: (d) => d.write_iops, await: (d) => d.await_ms, util: (d) => d.utilization_percent,
    },
    { key: "name", dir: "asc" },
  );

  if (!p) return <NoData what="disk IO" />;
  const byName = [...devices].sort((a, b) => a.name.localeCompare(b.name));
  const chartProps = { range, onRangeChange: setRange, xDomain: res.data ? ([res.data.since, res.data.until] as [number, number]) : undefined, loading: res.refreshing, error: res.error, onRetry: res.reload };
  const selector = (
    <select className="input w-auto py-0.5 text-xs" value={dev} onChange={(e) => setDev(e.target.value)} aria-label="Disk">
      <option value={ALL}>All disks</option>
      {byName.map((d) => (
        <option key={d.name} value={d.name}>
          {d.name}
        </option>
      ))}
    </select>
  );
  return (
    <div className="space-y-4">
      <Section title={`Disk IO · ${formatNumber(p.data.interval_seconds, 1)} s sample · updated ${relativeTime(p.collected_at)}`}>
        <div className="overflow-x-auto">
          <table className="table-base tabular">
            <thead>
              <tr>
                <SortTh sort={sort} k="name">Disk</SortTh>
                <SortTh sort={sort} k="read" numeric>Read</SortTh>
                <SortTh sort={sort} k="write" numeric>Write</SortTh>
                <SortTh sort={sort} k="riops" numeric>Read IOPS</SortTh>
                <SortTh sort={sort} k="wiops" numeric>Write IOPS</SortTh>
                <SortTh sort={sort} k="await" numeric>Avg. latency</SortTh>
                <SortTh sort={sort} k="util" defaultDir="desc" className="w-48">Busy</SortTh>
              </tr>
            </thead>
            <tbody>
              {devices.map((d) => (
                <tr
                  key={d.name}
                  className={`cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50 ${dev === d.name ? "bg-blue-50 dark:bg-blue-950/30" : ""}`}
                  onClick={() => setDev(dev === d.name ? ALL : d.name)}
                  title="Show history for this disk"
                >
                  <td className="font-medium">{d.name}</td>
                  <td className="text-right">{rate(d.read_bytes_per_sec)}</td>
                  <td className="text-right">{rate(d.write_bytes_per_sec)}</td>
                  <td className="text-right">{formatNumber(d.read_iops, 1)}</td>
                  <td className="text-right">{formatNumber(d.write_iops, 1)}</td>
                  <td className="text-right">{d.await_ms == null ? "–" : `${formatNumber(d.await_ms, 1)} ms`}</td>
                  <td>
                    <UsageBar percent={d.utilization_percent} warn={t.disk_io_warn} crit={t.disk_io_crit} />
                  </td>
                </tr>
              ))}
              {devices.length === 0 && (
                <tr>
                  <td colSpan={7} className="text-center text-zinc-500">
                    No physical disks reported
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        <p className="help">Busy = share of the sample time the disk was working on requests. Click a disk to see its history.</p>
      </Section>
      <HistoryChart title={dev === ALL ? "Disk utilization (busiest disk)" : `Utilization of ${dev}`} series={util} yMax={100} yFormat={pct} thresholds={thresholds(t.disk_io_warn, t.disk_io_crit)} extra={selector} {...chartProps} />
      <HistoryChart title={dev === ALL ? "Disk throughput (all disks)" : `Throughput of ${dev}`} series={throughput} yFormat={rate} extra={selector} {...chartProps} />
    </div>
  );
}

// ---------------- Network IO ----------------
export function NetIoTab({ serverId, detail, t }: TabProps) {
  const p = detail.latest.net_io as ResultPoint<NetIoData> | undefined;
  const [range, setRange] = useState<RangeId>("24h");
  const [nic, setNic] = useState<string>(ALL);
  const res = useResults<NetIoData>(serverId, "net_io", range, p?.id);

  const pick = (d: NetIoData) => (nic === ALL ? d.interfaces : d.interfaces.filter((x) => x.name === nic));
  const throughput = useMemo(
    () =>
      seriesFrom(res.data?.points ?? [], [
        { name: "Receive", color: seriesColor(0), get: (d: NetIoData) => (pick(d).length ? sum(pick(d).map((x) => x.rx_bytes_per_sec)) : null) },
        { name: "Transmit", color: seriesColor(1), get: (d: NetIoData) => (pick(d).length ? sum(pick(d).map((x) => x.tx_bytes_per_sec)) : null) },
      ]),
    [res.data, nic],
  );
  const util = useMemo(
    () =>
      seriesFrom(res.data?.points ?? [], [
        { name: nic === ALL ? "Busiest link" : nic, color: seriesColor(0), get: (d: NetIoData) => maxOrNull(pick(d).flatMap((x) => (x.utilization_percent == null ? [] : [x.utilization_percent]))) },
      ]),
    [res.data, nic],
  );

  const [ifaces, sort] = useSort(
    p?.data.interfaces ?? NO_IFACES,
    {
      name: (i) => i.name, state: (i) => i.operstate, speed: (i) => i.speed_mbps, rx: (i) => i.rx_bytes_per_sec, tx: (i) => i.tx_bytes_per_sec,
      pps: (i) => i.rx_packets_per_sec + i.tx_packets_per_sec, errors: (i) => i.rx_errors + i.tx_errors, drops: (i) => i.rx_dropped + i.tx_dropped,
      util: (i) => i.utilization_percent,
    },
    { key: "name", dir: "asc" },
  );

  if (!p) return <NoData what="network interface" />;
  const ifacesByName = [...ifaces].sort((a, b) => a.name.localeCompare(b.name));
  const anySpeed = ifaces.some((i) => i.speed_mbps != null);
  const chartProps = { range, onRangeChange: setRange, xDomain: res.data ? ([res.data.since, res.data.until] as [number, number]) : undefined, loading: res.refreshing, error: res.error, onRetry: res.reload };
  const selector = (
    <select className="input w-auto py-0.5 text-xs" value={nic} onChange={(e) => setNic(e.target.value)} aria-label="Interface">
      <option value={ALL}>All interfaces</option>
      {ifacesByName.map((i) => (
        <option key={i.name} value={i.name}>
          {i.name}
        </option>
      ))}
    </select>
  );
  return (
    <div className="space-y-4">
      <Section title={`Network interfaces · ${formatNumber(p.data.interval_seconds, 1)} s sample · updated ${relativeTime(p.collected_at)}`}>
        <div className="overflow-x-auto">
          <table className="table-base tabular">
            <thead>
              <tr>
                <SortTh sort={sort} k="name">Interface</SortTh>
                <SortTh sort={sort} k="state">State</SortTh>
                <SortTh sort={sort} k="speed" numeric>Speed</SortTh>
                <SortTh sort={sort} k="rx" numeric>Receive</SortTh>
                <SortTh sort={sort} k="tx" numeric>Transmit</SortTh>
                <SortTh sort={sort} k="pps" numeric>Packets/s (rx / tx)</SortTh>
                <SortTh sort={sort} k="errors" numeric>Errors</SortTh>
                <SortTh sort={sort} k="drops" numeric>Drops</SortTh>
                <SortTh sort={sort} k="util" defaultDir="desc" className="w-40">Link load</SortTh>
              </tr>
            </thead>
            <tbody>
              {ifaces.map((i) => (
                <tr
                  key={i.name}
                  className={`cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50 ${nic === i.name ? "bg-blue-50 dark:bg-blue-950/30" : ""}`}
                  onClick={() => setNic(nic === i.name ? ALL : i.name)}
                  title="Show history for this interface"
                >
                  <td className="font-medium">{i.name}</td>
                  <td className={i.operstate === "up" ? "text-emerald-700 dark:text-emerald-400" : "text-zinc-500"}>{i.operstate}</td>
                  <td className="text-right">{i.speed_mbps == null ? "–" : i.speed_mbps >= 1000 ? `${i.speed_mbps / 1000} Gbit/s` : `${i.speed_mbps} Mbit/s`}</td>
                  <td className="text-right">{rate(i.rx_bytes_per_sec)}</td>
                  <td className="text-right">{rate(i.tx_bytes_per_sec)}</td>
                  <td className="text-right">
                    {formatNumber(i.rx_packets_per_sec, 1)} / {formatNumber(i.tx_packets_per_sec, 1)}
                  </td>
                  <td className={`text-right ${i.rx_errors + i.tx_errors > 0 ? "font-medium text-amber-600 dark:text-amber-400" : ""}`}>{i.rx_errors + i.tx_errors}</td>
                  <td className="text-right">{i.rx_dropped + i.tx_dropped}</td>
                  <td>{i.utilization_percent == null ? <span className="text-xs text-zinc-400">no link speed</span> : <UsageBar percent={i.utilization_percent} warn={t.net_util_warn} crit={t.net_util_crit} />}</td>
                </tr>
              ))}
              {ifaces.length === 0 && (
                <tr>
                  <td colSpan={9} className="text-center text-zinc-500">
                    No interfaces reported
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        <p className="help">Errors and drops are counted during the sample. Link load needs a reported link speed (virtual NICs often report none). Click an interface to see its history.</p>
      </Section>
      <HistoryChart title={nic === ALL ? "Network throughput (all interfaces)" : `Throughput of ${nic}`} series={throughput} yFormat={rate} extra={selector} {...chartProps} />
      {anySpeed && <HistoryChart title={nic === ALL ? "Link utilization (busiest link)" : `Link utilization of ${nic}`} series={util} yMax={100} yFormat={pct} thresholds={thresholds(t.net_util_warn, t.net_util_crit)} extra={selector} {...chartProps} />}
    </div>
  );
}
