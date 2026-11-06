import type { Issue, RunStatus, StatusColor } from "../api/types";

export interface StatusStyle {
  label: string;
  /** Tailwind classes for a solid dot/indicator */
  dot: string;
  /** Tailwind classes for a soft badge (bg + text + ring) */
  badge: string;
  /** Tailwind class for a card's accent border */
  border: string;
}

const STATUS_STYLES: Record<StatusColor, StatusStyle> = {
  green: {
    label: "Healthy",
    dot: "bg-status-good",
    badge: "bg-status-good/12 text-green-800 dark:text-green-300 ring-status-good/30",
    border: "border-l-status-good",
  },
  yellow: {
    label: "Attention",
    dot: "bg-status-warning",
    badge: "bg-status-warning/15 text-amber-800 dark:text-amber-300 ring-status-warning/40",
    border: "border-l-status-warning",
  },
  red: {
    label: "Critical",
    dot: "bg-status-critical",
    badge: "bg-status-critical/12 text-red-800 dark:text-red-300 ring-status-critical/30",
    border: "border-l-status-critical",
  },
  unknown: {
    label: "Unknown",
    dot: "bg-zinc-400",
    badge: "bg-zinc-400/15 text-zinc-700 dark:text-zinc-300 ring-zinc-400/30",
    border: "border-l-zinc-400",
  },
};

export function statusStyle(s: StatusColor | string | null | undefined): StatusStyle {
  if (s && s in STATUS_STYLES) return STATUS_STYLES[s as StatusColor];
  return STATUS_STYLES.unknown;
}

/** Sort weight: worst first. */
export function statusRank(s: StatusColor): number {
  return { red: 0, yellow: 1, unknown: 2, green: 3 }[s] ?? 2;
}

export type Level = "ok" | "warn" | "crit" | "none";

/** Classify a metric value against warn/crit thresholds (value >= threshold triggers). */
export function metricLevel(value: number | null | undefined, warn: number, crit: number): Level {
  if (value === null || value === undefined || !Number.isFinite(value)) return "none";
  if (value >= crit) return "crit";
  if (value >= warn) return "warn";
  return "ok";
}

export function levelToStatus(l: Level): StatusColor {
  return l === "crit" ? "red" : l === "warn" ? "yellow" : l === "ok" ? "green" : "unknown";
}

/** Fill class for usage bars / meters by level. */
export function levelFill(l: Level): string {
  return l === "crit" ? "bg-status-critical" : l === "warn" ? "bg-status-warning" : l === "ok" ? "bg-series-1" : "bg-zinc-400";
}

export function issueStatus(i: Issue): StatusColor {
  return i.severity === "critical" ? "red" : "yellow";
}

/** Worst status from a list of issues (green if none). */
/** Worst status implied by the issues; muted issues are ignored. */
export function worstIssueStatus(issues: Issue[]): StatusColor {
  const active = issues.filter((i) => !i.muted);
  if (active.some((i) => i.severity === "critical")) return "red";
  if (active.length > 0) return "yellow";
  return "green";
}

export function runStatusStyle(s: RunStatus): { label: string; badge: string } {
  switch (s) {
    case "success":
      return { label: "Success", badge: STATUS_STYLES.green.badge };
    case "failed":
      return { label: "Failed", badge: STATUS_STYLES.red.badge };
    case "running":
      return { label: "Running", badge: "bg-series-1/12 text-blue-800 dark:text-blue-300 ring-series-1/30" };
    default:
      return { label: String(s), badge: STATUS_STYLES.unknown.badge };
  }
}

/** Categorical series colors in fixed order (dataviz reference palette, via CSS vars for light/dark). */
export const SERIES_COLORS = [1, 2, 3, 4, 5, 6, 7, 8].map((i) => `var(--series-${i})`);
export function seriesColor(i: number): string {
  return SERIES_COLORS[Math.min(i, SERIES_COLORS.length - 1)];
}
