export type RangeId = "1h" | "6h" | "24h" | "7d" | "30d";

export const RANGES: { id: RangeId; label: string; seconds: number; limit: number }[] = [
  { id: "1h", label: "1h", seconds: 3600, limit: 500 },
  { id: "6h", label: "6h", seconds: 6 * 3600, limit: 1000 },
  { id: "24h", label: "24h", seconds: 86400, limit: 2000 },
  { id: "7d", label: "7d", seconds: 7 * 86400, limit: 5000 },
  { id: "30d", label: "30d", seconds: 30 * 86400, limit: 10000 },
];

export function rangeInfo(id: RangeId) {
  return RANGES.find((r) => r.id === id) ?? RANGES[2];
}

/** RFC 3339 timestamp `seconds` before `now` (for the `since` query param). */
export function sinceFor(id: RangeId, now: number = Date.now()): string {
  return new Date(now - rangeInfo(id).seconds * 1000).toISOString();
}

/**
 * Downsample a time series to at most `max` points by bucket-averaging, keeping
 * nulls as gaps when a whole bucket is null. Keeps charts light for long ranges.
 */
export function downsample(points: { t: number; v: number | null }[], max: number): { t: number; v: number | null }[] {
  if (points.length <= max || max <= 0) return points;
  const size = Math.ceil(points.length / max);
  const out: { t: number; v: number | null }[] = [];
  for (let i = 0; i < points.length; i += size) {
    const chunk = points.slice(i, i + size);
    const vals = chunk.map((p) => p.v).filter((v): v is number => v !== null);
    const t = chunk[Math.floor(chunk.length / 2)].t;
    out.push({ t, v: vals.length ? vals.reduce((a, b) => a + b, 0) / vals.length : null });
  }
  return out;
}
