import { useEffect, useMemo, useRef, useState } from "react";
import { niceCeil } from "../lib/format";

export interface ChartPoint {
  t: number; // epoch ms
  v: number | null; // null = gap
}
export interface ChartSeries {
  name: string;
  /** CSS color (use the categorical slot vars: var(--series-1) …) */
  color: string;
  points: ChartPoint[];
}
export interface Threshold {
  value: number;
  label: string;
  kind: "warn" | "crit";
}

interface Props {
  series: ChartSeries[];
  height?: number;
  /** fixed y max (e.g. 100 for percentages); otherwise derived from data + thresholds */
  yMax?: number;
  yFormat?: (v: number) => string;
  /** x domain in epoch ms; defaults to data extent */
  xDomain?: [number, number];
  thresholds?: Threshold[];
  /** add a ~10% wash under single-series lines */
  area?: boolean;
  /** dim while refetching (keeps the previous frame) */
  dimmed?: boolean;
  ariaLabel?: string;
}

const PAD = { top: 10, right: 12, bottom: 24, left: 44 };
const THRESHOLD_COLOR = { warn: "#fab219", crit: "#d03b3b" };

function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [w, setW] = useState(600);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const cw = entries[0]?.contentRect.width;
      if (cw) setW(Math.max(200, Math.floor(cw)));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w] as const;
}

function timeTickFormat(span: number): (t: number) => string {
  if (span <= 36 * 3600_000) return (t) => new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  return (t) => new Date(t).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** Nearest point in a sorted series by time (binary search). */
function nearest(points: ChartPoint[], t: number): ChartPoint | null {
  if (points.length === 0) return null;
  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (points[mid].t < t) lo = mid + 1;
    else hi = mid;
  }
  const a = points[lo];
  const b = points[lo - 1];
  return b && Math.abs(b.t - t) < Math.abs(a.t - t) ? b : a;
}

/**
 * Lightweight responsive SVG line chart: 2px lines, hairline grid, one y-axis,
 * crosshair + tooltip listing every series at the hovered time, legend for 2+ series.
 */
export function LineChart({ series, height = 220, yMax, yFormat = (v) => String(v), xDomain, thresholds = [], area = true, dimmed, ariaLabel }: Props) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [hoverT, setHoverT] = useState<number | null>(null);

  const allPts = useMemo(() => series.flatMap((s) => s.points), [series]);
  const values = allPts.map((p) => p.v).filter((v): v is number => v !== null && Number.isFinite(v));
  const hasData = values.length > 0;

  const [x0, x1] = useMemo<[number, number]>(() => {
    if (xDomain) return xDomain;
    if (allPts.length === 0) return [Date.now() - 3600_000, Date.now()];
    let lo = Infinity;
    let hi = -Infinity;
    for (const p of allPts) {
      if (p.t < lo) lo = p.t;
      if (p.t > hi) hi = p.t;
    }
    if (lo === hi) return [lo - 60_000, hi + 60_000];
    return [lo, hi];
  }, [xDomain, allPts]);

  const top = yMax ?? niceCeil(Math.max(...values, ...thresholds.map((t) => t.value * 1.1), 0) || 1);
  const ticksY = useMemo(() => {
    const step = niceCeil(top / 4);
    const out: number[] = [];
    for (let v = 0; v <= top + step * 1e-9; v += step) out.push(Number(v.toFixed(10)));
    return out;
  }, [top]);
  const yTop = ticksY[ticksY.length - 1] || top;

  const iw = width - PAD.left - PAD.right;
  const ih = height - PAD.top - PAD.bottom;
  const sx = (t: number) => PAD.left + ((t - x0) / (x1 - x0 || 1)) * iw;
  const sy = (v: number) => PAD.top + ih - (Math.min(v, yTop) / (yTop || 1)) * ih;

  const xFmt = timeTickFormat(x1 - x0);
  const ticksX = useMemo(() => {
    const n = Math.max(2, Math.min(6, Math.floor(iw / 110)));
    return Array.from({ length: n }, (_, i) => x0 + ((x1 - x0) * i) / (n - 1));
  }, [x0, x1, iw]);

  const paths = series.map((s) => {
    let d = "";
    let areaD = "";
    let seg: ChartPoint[] = [];
    const flush = () => {
      if (seg.length === 0) return;
      d += seg.map((p, i) => `${i === 0 ? "M" : "L"}${sx(p.t).toFixed(1)},${sy(p.v as number).toFixed(1)}`).join("");
      areaD +=
        `M${sx(seg[0].t).toFixed(1)},${sy(0)}` +
        seg.map((p) => `L${sx(p.t).toFixed(1)},${sy(p.v as number).toFixed(1)}`).join("") +
        `L${sx(seg[seg.length - 1].t).toFixed(1)},${sy(0)}Z`;
      seg = [];
    };
    for (const p of s.points) {
      if (p.v === null || !Number.isFinite(p.v)) flush();
      else seg.push(p);
    }
    flush();
    const last = [...s.points].reverse().find((p) => p.v !== null);
    return { s, d, areaD, last };
  });

  const onMove = (e: React.PointerEvent<SVGRectElement>) => {
    const rect = (e.currentTarget.ownerSVGElement as SVGSVGElement).getBoundingClientRect();
    const px = e.clientX - rect.left;
    const t = x0 + ((px - PAD.left) / (iw || 1)) * (x1 - x0);
    // snap to nearest data timestamp across series
    let best: number | null = null;
    for (const s of series) {
      const n = nearest(s.points, t);
      if (n && (best === null || Math.abs(n.t - t) < Math.abs(best - t))) best = n.t;
    }
    setHoverT(best);
  };

  const hoverRows =
    hoverT === null
      ? []
      : series.map((s) => {
          const n = nearest(s.points, hoverT);
          return { s, v: n && n.t === hoverT ? n.v : n?.v ?? null };
        });
  const hx = hoverT !== null ? sx(hoverT) : 0;
  const tooltipLeft = hx > width / 2;

  return (
    <div className={`relative transition-opacity ${dimmed ? "opacity-50" : ""}`} ref={ref}>
      {series.length >= 2 && (
        <div className="mb-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-zinc-600 dark:text-zinc-400">
          {series.map((s) => (
            <span key={s.name} className="inline-flex items-center gap-1.5">
              <span className="inline-block h-0.5 w-3.5 rounded" style={{ background: s.color }} />
              {s.name}
            </span>
          ))}
        </div>
      )}
      <svg width={width} height={height} role="img" aria-label={ariaLabel ?? series.map((s) => s.name).join(", ")} className="block select-none">
        {/* grid + y ticks */}
        {ticksY.map((v) => (
          <g key={v}>
            <line x1={PAD.left} x2={width - PAD.right} y1={sy(v)} y2={sy(v)} stroke={v === 0 ? "var(--axis)" : "var(--grid)"} strokeWidth={1} shapeRendering="crispEdges" />
            <text x={PAD.left - 6} y={sy(v)} dy="0.32em" textAnchor="end" fontSize={11} fill="var(--text-muted)" className="tabular">
              {yFormat(v)}
            </text>
          </g>
        ))}
        {/* x ticks */}
        {ticksX.map((t, i) => (
          <text
            key={i}
            x={sx(t)}
            y={height - 6}
            textAnchor={i === 0 ? "start" : i === ticksX.length - 1 ? "end" : "middle"}
            fontSize={11}
            fill="var(--text-muted)"
            className="tabular"
          >
            {xFmt(t)}
          </text>
        ))}
        {/* thresholds */}
        {thresholds
          .filter((th) => th.value <= yTop)
          .map((th) => (
            <g key={th.label}>
              <line x1={PAD.left} x2={width - PAD.right} y1={sy(th.value)} y2={sy(th.value)} stroke={THRESHOLD_COLOR[th.kind]} strokeOpacity={0.7} strokeWidth={1} shapeRendering="crispEdges" />
              <text x={width - PAD.right - 2} y={sy(th.value) - 3} textAnchor="end" fontSize={10} fill="var(--text-muted)">
                {th.label}
              </text>
            </g>
          ))}
        {/* series */}
        {hasData &&
          paths.map(({ s, d, areaD }) => (
            <g key={s.name}>
              {area && series.length === 1 && <path d={areaD} fill={s.color} fillOpacity={0.1} stroke="none" />}
              <path d={d} fill="none" stroke={s.color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
            </g>
          ))}
        {/* end dots */}
        {hasData &&
          paths.map(({ s, last }) =>
            last && last.v !== null ? <circle key={s.name} cx={sx(last.t)} cy={sy(last.v)} r={4} fill={s.color} stroke="var(--surface-1)" strokeWidth={2} /> : null,
          )}
        {/* crosshair */}
        {hoverT !== null && (
          <g pointerEvents="none">
            <line x1={hx} x2={hx} y1={PAD.top} y2={PAD.top + ih} stroke="var(--text-muted)" strokeWidth={1} shapeRendering="crispEdges" />
            {hoverRows.map(({ s, v }) =>
              v !== null ? <circle key={s.name} cx={hx} cy={sy(v)} r={4} fill={s.color} stroke="var(--surface-1)" strokeWidth={2} /> : null,
            )}
          </g>
        )}
        {!hasData && (
          <text x={width / 2} y={height / 2} textAnchor="middle" fontSize={13} fill="var(--text-muted)">
            No data in this time range
          </text>
        )}
        <rect
          x={PAD.left}
          y={PAD.top}
          width={Math.max(0, iw)}
          height={Math.max(0, ih)}
          fill="transparent"
          onPointerMove={hasData ? onMove : undefined}
          onPointerLeave={() => setHoverT(null)}
        />
      </svg>
      {hoverT !== null && (
        <div
          className="pointer-events-none absolute z-10 min-w-36 rounded-md border border-zinc-200 bg-white px-2.5 py-1.5 text-xs shadow-lg dark:border-zinc-700 dark:bg-zinc-800"
          style={{
            top: (series.length >= 2 ? 24 : 0) + PAD.top,
            left: tooltipLeft ? undefined : hx + 12,
            right: tooltipLeft ? width - hx + 12 : undefined,
          }}
        >
          <div className="mb-1 text-zinc-500 dark:text-zinc-400">{new Date(hoverT).toLocaleString()}</div>
          {hoverRows.map(({ s, v }) => (
            <div key={s.name} className="flex items-center gap-2">
              <span className="inline-block h-0.5 w-3 rounded" style={{ background: s.color }} />
              <span className="tabular font-semibold text-zinc-900 dark:text-zinc-100">{v === null ? "–" : yFormat(v)}</span>
              <span className="text-zinc-500 dark:text-zinc-400">{s.name}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Tiny inline trend line (no axes, no hover) for cards. */
export function Sparkline({ values, width = 100, height = 28, color = "var(--series-1)" }: { values: number[]; width?: number; height?: number; color?: string }) {
  if (values.length < 2) return null;
  const max = Math.max(...values, 1e-9);
  const min = Math.min(...values, 0);
  const d = values
    .map((v, i) => `${i === 0 ? "M" : "L"}${((i / (values.length - 1)) * (width - 4) + 2).toFixed(1)},${(height - 2 - ((v - min) / (max - min || 1)) * (height - 4)).toFixed(1)}`)
    .join("");
  return (
    <svg width={width} height={height} aria-hidden>
      <path d={d} fill="none" stroke={color} strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  );
}
