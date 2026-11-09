import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, FileText, Scissors, XCircle } from "lucide-react";
import { useSearchParams } from "react-router-dom";
import { api } from "../../api/client";
import type { LogFile } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { formatBytes, formatDateTime, relativeTime } from "../../lib/format";
import { filterFindings, findingsByLine, numberedLines, type SeverityFilter } from "../../lib/logs";
import { EmptyState, ErrorBox, Section, Spinner, Toggle } from "../../components/ui";
import type { TabProps } from "./ServerDetailPage";

const MAX_RENDER_LINES = 20000;

function Counts({ f }: { f: Pick<LogFile, "error_count" | "warning_count"> }) {
  return (
    <span className="tabular inline-flex items-center gap-2 text-xs">
      <span className={`inline-flex items-center gap-0.5 ${f.error_count > 0 ? "font-semibold text-red-700 dark:text-red-400" : "text-zinc-400"}`}>
        <XCircle className="size-3.5" />
        {f.error_count}
      </span>
      <span className={`inline-flex items-center gap-0.5 ${f.warning_count > 0 ? "font-semibold text-amber-700 dark:text-amber-400" : "text-zinc-400"}`}>
        <AlertTriangle className="size-3.5" />
        {f.warning_count}
      </span>
    </span>
  );
}

function LogDetail({ id }: { id: number }) {
  const res = useAsync(() => api.getLog(id), [id]);
  const [sev, setSev] = useState<SeverityFilter>("all");
  const [onlyMatches, setOnlyMatches] = useState(false);
  const contentRef = useRef<HTMLDivElement>(null);
  const [flash, setFlash] = useState<number | null>(null);

  const lineSev = useMemo(() => findingsByLine(res.data?.findings ?? []), [res.data]);
  const lines = useMemo(() => numberedLines(res.data?.content ?? ""), [res.data]);
  const findings = useMemo(() => filterFindings(res.data?.findings ?? [], sev), [res.data, sev]);
  const visibleLines = useMemo(() => {
    let ls = lines;
    if (onlyMatches) ls = ls.filter((l) => {
      const s = lineSev.get(l.no);
      return s && (sev === "all" || s === sev);
    });
    return ls.length > MAX_RENDER_LINES ? ls.slice(ls.length - MAX_RENDER_LINES) : ls;
  }, [lines, onlyMatches, lineSev, sev]);

  useEffect(() => {
    if (flash === null) return;
    const el = contentRef.current?.querySelector<HTMLElement>(`[data-line="${flash}"]`);
    el?.scrollIntoView({ block: "center", behavior: "smooth" });
    const t = window.setTimeout(() => setFlash(null), 1500);
    return () => window.clearTimeout(t);
  }, [flash]);

  if (res.loading) return <Spinner />;
  if (res.error || !res.data) return <ErrorBox error={res.error ?? "Not found"} onRetry={() => void res.reload()} />;
  const d = res.data;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
        <span className="font-mono font-semibold">{d.path}</span>
        <span className="text-zinc-500">collected {formatDateTime(d.collected_at)}</span>
        <span className="text-zinc-500">{formatBytes(d.size_bytes)}</span>
        {d.truncated && (
          <span className="inline-flex items-center gap-1 text-xs text-amber-700 dark:text-amber-400">
            <Scissors className="size-3.5" /> only the tail was transferred
          </span>
        )}
        <Counts f={d} />
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <div className="inline-flex rounded-md border border-zinc-300 p-0.5 dark:border-zinc-700" role="group" aria-label="Severity filter">
          {(["all", "error", "warning"] as SeverityFilter[]).map((s) => (
            <button
              key={s}
              onClick={() => setSev(s)}
              aria-pressed={sev === s}
              className={`rounded px-2.5 py-0.5 text-xs font-medium capitalize ${
                sev === s ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900" : "text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
              }`}
            >
              {s === "all" ? "All" : s === "error" ? `Errors (${d.error_count})` : `Warnings (${d.warning_count})`}
            </button>
          ))}
        </div>
        <Toggle checked={onlyMatches} onChange={setOnlyMatches} label="Only show matching lines in content" />
      </div>

      <div>
        <h4 className="mb-2 text-xs font-semibold uppercase tracking-wide text-zinc-500">Findings ({findings.length})</h4>
        {findings.length === 0 ? (
          <div className="text-sm text-zinc-500">No findings for this filter.</div>
        ) : (
          <ul className="max-h-60 divide-y divide-zinc-100 overflow-auto rounded-md border border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
            {findings.map((f, i) => (
              <li key={i}>
                <button className="flex w-full items-start gap-2 px-2 py-1 text-left font-mono text-xs hover:bg-zinc-50 dark:hover:bg-zinc-800/60" onClick={() => setFlash(f.line_no)} title="Jump to line">
                  {f.severity === "error" ? <XCircle className="mt-0.5 size-3.5 shrink-0 text-status-critical" /> : <AlertTriangle className="mt-0.5 size-3.5 shrink-0 text-amber-500" />}
                  <span className="tabular w-12 shrink-0 text-right text-zinc-400">{f.line_no}</span>
                  <span className="min-w-0 break-all">{f.line}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      <div>
        <h4 className="mb-2 text-xs font-semibold uppercase tracking-wide text-zinc-500">
          Content{lines.length > MAX_RENDER_LINES && !onlyMatches ? ` (last ${MAX_RENDER_LINES} of ${lines.length} lines)` : ` (${visibleLines.length} lines)`}
        </h4>
        <div ref={contentRef} className="max-h-[36rem] overflow-auto rounded-md border border-zinc-200 bg-zinc-50 py-1 font-mono text-xs leading-5 dark:border-zinc-800 dark:bg-zinc-950">
          {visibleLines.length === 0 && <div className="px-3 py-2 text-zinc-500">{d.content ? "No matching lines." : "Empty file."}</div>}
          {visibleLines.map((l) => {
            const s = lineSev.get(l.no);
            const dim = s && sev !== "all" && s !== sev;
            const cls =
              s === "error" && !dim
                ? "bg-red-100 text-red-900 dark:bg-red-950/60 dark:text-red-200 border-l-status-critical"
                : s === "warning" && !dim
                  ? "bg-amber-100 text-amber-900 dark:bg-amber-950/50 dark:text-amber-200 border-l-status-warning"
                  : "border-l-transparent";
            return (
              <div key={l.no} data-line={l.no} className={`flex border-l-4 ${cls} ${flash === l.no ? "ring-2 ring-blue-500 ring-inset" : ""}`}>
                <span className="tabular w-14 shrink-0 select-none pr-3 text-right text-zinc-400">{l.no}</span>
                <span className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-3">{l.text}</span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export function LogsTab({ serverId, detail }: TabProps) {
  const [history, setHistory] = useState(false);
  const res = useAsync(() => api.listLogs(serverId, !history), [serverId, history, detail.latest.logs?.id, detail.latest.webserver?.id]);
  // deep link ?tab=logs&log=<id> (e.g. from the Web server tab)
  const [params] = useSearchParams();
  const [selected, setSelected] = useState<number | null>(Number(params.get("log")) || null);
  const files = useMemo(
    () => [...(res.data ?? [])].sort((a, b) => (history ? Date.parse(b.collected_at) - Date.parse(a.collected_at) : a.path.localeCompare(b.path))),
    [res.data, history],
  );

  useEffect(() => {
    if (selected === null && files.length > 0 && !history) {
      const worst = [...files].sort((a, b) => b.error_count - a.error_count || b.warning_count - a.warning_count)[0];
      setSelected(worst.id);
    }
  }, [files, selected, history]);

  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(16rem,22rem)_1fr]">
      <Section
        title="Collected log files"
        actions={<Toggle checked={history} onChange={setHistory} label="History" />}
        className="self-start"
      >
        {res.loading && <Spinner />}
        {res.error && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
        {res.data && files.length === 0 && <EmptyState title="No logs collected yet" />}
        <ul className="-mx-2 max-h-[40rem] overflow-auto">
          {files.map((f) => (
            <li key={f.id}>
              <button
                onClick={() => setSelected(f.id)}
                className={`flex w-full flex-col gap-0.5 rounded-md px-2 py-1.5 text-left ${selected === f.id ? "bg-blue-50 ring-1 ring-blue-500/40 dark:bg-blue-950/40" : "hover:bg-zinc-50 dark:hover:bg-zinc-800/60"}`}
              >
                <span className="flex items-center gap-1.5 font-mono text-xs font-medium break-all">
                  <FileText className="size-3.5 shrink-0 text-zinc-400" />
                  {f.path}
                </span>
                <span className="flex items-center justify-between gap-2 pl-5 text-xs text-zinc-500">
                  <span title={formatDateTime(f.collected_at)}>
                    {relativeTime(f.collected_at)} · {formatBytes(f.size_bytes)}
                    {f.truncated ? " · tail" : ""}
                  </span>
                  <Counts f={f} />
                </span>
              </button>
            </li>
          ))}
        </ul>
      </Section>
      <Section>{selected === null ? <EmptyState title="Select a log file" /> : <LogDetail key={selected} id={selected} />}</Section>
    </div>
  );
}
