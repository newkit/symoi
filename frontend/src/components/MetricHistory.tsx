import { useMemo, useState, type ReactNode } from "react";
import { Table2, LineChart as LineIcon, RefreshCw } from "lucide-react";
import { api } from "../api/client";
import type { ResultPoint, TaskKind } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { downsample, RANGES, rangeInfo, sinceFor, type RangeId } from "../lib/timeRange";
import { LineChart, type ChartSeries, type Threshold } from "./LineChart";
import { ErrorBox } from "./ui";
import { formatDateTime } from "../lib/format";

export function TimeRangePicker({ value, onChange }: { value: RangeId; onChange: (r: RangeId) => void }) {
  return (
    <div className="inline-flex rounded-md border border-zinc-300 p-0.5 dark:border-zinc-700" role="group" aria-label="Time range">
      {RANGES.map((r) => (
        <button
          key={r.id}
          onClick={() => onChange(r.id)}
          aria-pressed={value === r.id}
          className={`rounded px-2 py-0.5 text-xs font-medium ${
            value === r.id ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900" : "text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
          }`}
        >
          {r.label}
        </button>
      ))}
    </div>
  );
}

/** Fetch result history for one kind over a time range. */
export function useResults<T>(serverId: number, kind: TaskKind, range: RangeId, refreshKey: unknown = 0) {
  return useAsync<{ points: ResultPoint<T>[]; since: number; until: number }>(
    async () => {
      const now = Date.now();
      const since = sinceFor(range, now);
      const points = await api.results<T>(serverId, kind, { since, limit: rangeInfo(range).limit });
      return { points, since: Date.parse(since), until: now };
    },
    [serverId, kind, range, refreshKey],
    { keepPrevious: true },
  );
}

export interface SeriesDef<T> {
  name: string;
  color: string;
  get: (d: T) => number | null | undefined;
}

export function seriesFrom<T>(points: ResultPoint<T>[], defs: SeriesDef<T>[], maxPoints = 400): ChartSeries[] {
  return defs.map((def) => ({
    name: def.name,
    color: def.color,
    points: downsample(
      points.map((p) => {
        let v: number | null = null;
        try {
          const r = def.get(p.data);
          v = typeof r === "number" && Number.isFinite(r) ? r : null;
        } catch {
          v = null;
        }
        return { t: Date.parse(p.collected_at), v };
      }),
      maxPoints,
    ),
  }));
}

/** A chart card with its own range picker and a table-view toggle. */
export function HistoryChart({
  title,
  series,
  range,
  onRangeChange,
  xDomain,
  loading,
  error,
  onRetry,
  yMax,
  yFormat,
  thresholds,
  height,
  extra,
}: {
  title: ReactNode;
  series: ChartSeries[];
  range?: RangeId;
  onRangeChange?: (r: RangeId) => void;
  xDomain?: [number, number];
  loading?: boolean;
  error?: string | null;
  onRetry?: () => void;
  yMax?: number;
  yFormat?: (v: number) => string;
  thresholds?: Threshold[];
  height?: number;
  extra?: ReactNode;
}) {
  const [table, setTable] = useState(false);
  const fmt = yFormat ?? ((v: number) => String(v));
  const rows = useMemo(() => {
    if (!table) return [];
    const times = Array.from(new Set(series.flatMap((s) => s.points.map((p) => p.t)))).sort((a, b) => b - a);
    const maps = series.map((s) => new Map(s.points.map((p) => [p.t, p.v])));
    return times.slice(0, 500).map((t) => ({ t, vals: maps.map((m) => m.get(t) ?? null) }));
  }, [table, series]);

  return (
    <section className="card p-4">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-sm font-semibold text-zinc-800 dark:text-zinc-200">
          {title}
          {loading && <RefreshCw className="size-3.5 animate-spin text-zinc-400" />}
        </h3>
        <div className="flex items-center gap-2">
          {extra}
          {range && onRangeChange && <TimeRangePicker value={range} onChange={onRangeChange} />}
          <button className="btn-ghost p-1" onClick={() => setTable((t) => !t)} title={table ? "Show chart" : "Show table"} aria-label={table ? "Show chart" : "Show table"}>
            {table ? <LineIcon className="size-4" /> : <Table2 className="size-4" />}
          </button>
        </div>
      </div>
      {error && <ErrorBox error={error} onRetry={onRetry} />}
      {!error &&
        (table ? (
          <div className="max-h-72 overflow-auto">
            <table className="table-base tabular">
              <thead className="sticky top-0 bg-white dark:bg-zinc-900">
                <tr>
                  <th>Time</th>
                  {series.map((s) => (
                    <th key={s.name} className="text-right">
                      {s.name}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => (
                  <tr key={r.t}>
                    <td className="whitespace-nowrap">{formatDateTime(new Date(r.t).toISOString())}</td>
                    {r.vals.map((v, i) => (
                      <td key={i} className="text-right">
                        {v === null ? "–" : fmt(v)}
                      </td>
                    ))}
                  </tr>
                ))}
                {rows.length === 0 && (
                  <tr>
                    <td colSpan={series.length + 1} className="text-center text-zinc-500">
                      No data
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        ) : (
          <LineChart series={series} xDomain={xDomain} yMax={yMax} yFormat={yFormat} thresholds={thresholds} height={height} dimmed={loading && series.some((s) => s.points.length > 0)} />
        ))}
    </section>
  );
}

/** Convenience: fetch + chart one kind in one go. */
export function MetricHistory<T>({
  serverId,
  kind,
  title,
  defs,
  yMax,
  yFormat,
  thresholds,
  defaultRange = "24h",
  refreshKey,
  height,
}: {
  serverId: number;
  kind: TaskKind;
  title: ReactNode;
  defs: SeriesDef<T>[];
  yMax?: number;
  yFormat?: (v: number) => string;
  thresholds?: Threshold[];
  defaultRange?: RangeId;
  refreshKey?: unknown;
  height?: number;
}) {
  const [range, setRange] = useState<RangeId>(defaultRange);
  const res = useResults<T>(serverId, kind, range, refreshKey);
  const series = useMemo(() => seriesFrom(res.data?.points ?? [], defs), [res.data, defs]);
  return (
    <HistoryChart
      title={title}
      series={series}
      range={range}
      onRangeChange={setRange}
      xDomain={res.data ? [res.data.since, res.data.until] : undefined}
      loading={res.refreshing}
      error={res.error}
      onRetry={res.reload}
      yMax={yMax}
      yFormat={yFormat}
      thresholds={thresholds}
      height={height}
    />
  );
}
