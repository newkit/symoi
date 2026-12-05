import { useEffect, useMemo, useState } from "react";
import { ExternalLink, Save } from "lucide-react";
import { api, errorMessage } from "../../api/client";
import type { ResultPoint, VulnMinSeverity, VulnSeverity, VulnerabilitiesData } from "../../api/types";
import { useCan } from "../../components/Auth";
import { useToast } from "../../components/Toast";
import { EmptyState, ErrorBox, Section, Toggle } from "../../components/ui";
import { relativeTime } from "../../lib/format";
import { SEVERITY_ORDER, SOURCE_LABELS, VULN_MIN_OPTIONS, admits, countBySeverity, effectiveFilter, issueLevel, matchesQuery } from "../../lib/vulns";
import type { TabProps } from "./ServerDetailPage";

const SEV_CLS: Record<VulnSeverity, string> = {
  critical: "bg-red-600 text-white",
  high: "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300",
  medium: "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300",
  low: "bg-zinc-100 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
  unknown: "bg-zinc-50 text-zinc-500 dark:bg-zinc-900 dark:text-zinc-400",
};

function SeverityBadge({ s }: { s: VulnSeverity }) {
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${SEV_CLS[s]}`}>{s}</span>;
}

export function VulnerabilitiesTab({ detail, t }: TabProps) {
  const p = detail.latest.vulnerabilities as ResultPoint<VulnerabilitiesData> | undefined;
  const isAdmin = useCan("admin");
  const toast = useToast();
  const effective = p ? effectiveFilter(t, p.data) : { min: t.vuln_min_severity, onlyFixable: t.vuln_only_fixable };
  // the view starts with the filter in effect and can be widened without saving
  const [min, setMin] = useState<VulnMinSeverity>(effective.min);
  const [fixable, setFixable] = useState(effective.onlyFixable);
  const [query, setQuery] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    setMin(effective.min);
    setFixable(effective.onlyFixable);
  }, [effective.min, effective.onlyFixable]);

  const shown = useMemo(
    () => (p ? p.data.vulns.filter((v) => admits({ min, onlyFixable: fixable }, v) && matchesQuery(v, query)) : []),
    [p, min, fixable, query],
  );

  if (!p)
    return (
      <Section>
        <EmptyState title="No vulnerability data collected yet">Make sure a "Vulnerabilities" task targets this server, then run it.</EmptyState>
      </Section>
    );
  const d = p.data;
  const counts = countBySeverity(d.vulns);
  const changed = min !== effective.min || fixable !== effective.onlyFixable;
  const overridden = d.filter.min_severity !== null || d.filter.only_fixable !== null;

  const saveDefault = async () => {
    setSaving(true);
    try {
      const s = await api.getSettings();
      await api.putSettings({ ...s, vuln_min_severity: min, vuln_only_fixable: fixable });
      toast.success("Saved as the global vulnerability filter – the status updates on the next refresh");
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-4">
      <Section
        title={`Vulnerabilities · ${d.source ? SOURCE_LABELS[d.source] ?? d.source : "–"}${d.ecosystem ? ` (${d.ecosystem})` : ""} · updated ${relativeTime(p.collected_at)}`}
      >
        {!d.available ? (
          <EmptyState title="The vulnerability check cannot run on this server">{d.error}</EmptyState>
        ) : (
          <>
            {d.error && <ErrorBox error={d.error} />}
            <div className="mb-3 flex flex-wrap items-center gap-2 text-sm">
              <span className="text-zinc-500">{d.checked_packages} packages checked ·</span>
              {SEVERITY_ORDER.map((s) => (
                <span key={s} className="inline-flex items-center gap-1">
                  <SeverityBadge s={s} /> {counts[s]}
                </span>
              ))}
            </div>
            <div className="mb-3 flex flex-wrap items-center gap-4">
              <label className="flex items-center gap-2 text-sm">
                Show
                <select className="input w-auto py-1" value={min} onChange={(e) => setMin(e.target.value as VulnMinSeverity)} aria-label="Minimum severity">
                  {VULN_MIN_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
              <Toggle checked={fixable} onChange={setFixable} label="Only with a fix" />
              <input className="input w-56 py-1" placeholder="Search CVE, package…" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Search" />
              {changed && isAdmin && !overridden && (
                <button className="btn-secondary py-1" onClick={() => void saveDefault()} disabled={saving}>
                  <Save className="size-4" /> Save as global filter
                </button>
              )}
            </div>
            <p className="help mb-2">
              The filter in effect ({VULN_MIN_OPTIONS.find((o) => o.value === effective.min)?.label}
              {effective.onlyFixable ? ", only with a fix" : ""}
              {overridden ? ", set by the task" : ", global setting"}) decides the issues: critical / high with a fix → red, the others → yellow.
            </p>
            {shown.length === 0 ? (
              <EmptyState title={d.vulns.length === 0 ? "No known vulnerabilities" : "Nothing matches the filter"}>
                {d.vulns.length > 0 && `${d.vulns.length} vulnerabilities in total – widen the filter to see them.`}
              </EmptyState>
            ) : (
              <div className="overflow-x-auto">
                <table className="table-base">
                  <thead>
                    <tr>
                      <th>Severity</th>
                      <th>Vulnerability</th>
                      <th>Package</th>
                      <th>Installed</th>
                      <th>Fixed in</th>
                      <th>Summary</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shown.map((v) => (
                      <tr key={`${v.package}|${v.id}`} data-level={admits(effective, v) ? issueLevel(v) : "none"}>
                        <td className="whitespace-nowrap">
                          <SeverityBadge s={v.severity} />
                          {v.cvss_score !== null && <span className="ml-1 text-xs text-zinc-500">{v.cvss_score.toFixed(1)}</span>}
                          {v.rating && <div className="text-xs text-zinc-500">{v.rating}</div>}
                        </td>
                        <td className="whitespace-nowrap font-mono text-xs">
                          {v.url ? (
                            <a href={v.url} target="_blank" rel="noreferrer noopener" className="inline-flex items-center gap-1 text-blue-600 hover:underline dark:text-blue-400">
                              {v.id} <ExternalLink className="size-3" />
                            </a>
                          ) : (
                            v.id
                          )}
                          {v.aliases.filter((a) => a !== v.id).map((a) => (
                            <div key={a} className="text-zinc-500">
                              {a}
                            </div>
                          ))}
                        </td>
                        <td className="text-xs">
                          <span className="font-medium">{v.package}</span>
                          {v.binaries.length > 0 && !(v.binaries.length === 1 && v.binaries[0] === v.package) && (
                            <div className="max-w-48 truncate text-zinc-500" title={v.binaries.join(", ")}>
                              {v.binaries.join(", ")}
                            </div>
                          )}
                        </td>
                        <td className="font-mono text-xs">{v.installed ?? "–"}</td>
                        <td className="font-mono text-xs">{v.fixed ?? <span className="font-sans text-zinc-500">no fix yet</span>}</td>
                        <td className="max-w-md text-xs">{v.summary}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </>
        )}
      </Section>
      {d.not_covered.length > 0 && (
        <Section title={`Not covered (${d.not_covered.length})`}>
          <p className="help">
            No CVE database knows these packages (Proxmox's own packages); keep them current with the Proxmox updates:{" "}
            <span className="font-mono">{d.not_covered.join(", ")}</span>
          </p>
        </Section>
      )}
    </div>
  );
}
