import type { Settings, VulnMinSeverity, VulnSeverity, Vulnerability, VulnerabilitiesData } from "../api/types";

export const SEVERITY_ORDER: VulnSeverity[] = ["critical", "high", "medium", "low", "unknown"];

export const VULN_MIN_OPTIONS: { value: VulnMinSeverity; label: string }[] = [
  { value: "critical", label: "critical" },
  { value: "high", label: "high and above" },
  { value: "medium", label: "medium and above" },
  { value: "low", label: "low and above" },
  { value: "all", label: "all (incl. unknown)" },
];

const RANK: Record<VulnSeverity, number> = { unknown: 0, low: 1, medium: 2, high: 3, critical: 4 };

export interface VulnFilter {
  min: VulnMinSeverity;
  onlyFixable: boolean;
}

/** The filter in effect: the task's override, else the global setting (same rule as the backend). */
export function effectiveFilter(s: Pick<Settings, "vuln_min_severity" | "vuln_only_fixable">, d: Pick<VulnerabilitiesData, "filter">): VulnFilter {
  return { min: d.filter.min_severity ?? s.vuln_min_severity, onlyFixable: d.filter.only_fixable ?? s.vuln_only_fixable };
}

export function admits(f: VulnFilter, v: Pick<Vulnerability, "severity" | "fixed">): boolean {
  const sevOk = f.min === "all" || RANK[v.severity] >= RANK[f.min];
  return sevOk && (!f.onlyFixable || v.fixed !== null);
}

/** Issue level of an admitted entry: critical / high with a fix → critical, else warning. */
export function issueLevel(v: Pick<Vulnerability, "severity" | "fixed">): "critical" | "warning" {
  return v.fixed !== null && RANK[v.severity] >= RANK.high ? "critical" : "warning";
}

export function countBySeverity(vs: Pick<Vulnerability, "severity">[]): Record<VulnSeverity, number> {
  const out: Record<VulnSeverity, number> = { critical: 0, high: 0, medium: 0, low: 0, unknown: 0 };
  for (const v of vs) out[v.severity] += 1;
  return out;
}

/** Text search over id, CVE ids, package, binaries and summary. */
export function matchesQuery(v: Vulnerability, q: string): boolean {
  const s = q.trim().toLowerCase();
  if (!s) return true;
  return [v.id, ...v.aliases, v.package, ...v.binaries, v.summary ?? ""].some((x) => x.toLowerCase().includes(s));
}

export const SOURCE_LABELS: Record<string, string> = {
  osv: "OSV.dev",
  dnf: "dnf security advisories",
  pkg: "pkg audit (VuXML)",
};
