import { useState } from "react";
import { Link } from "react-router-dom";
import { AlertOctagon, AlertTriangle, CheckCircle2, Info, Sparkles } from "lucide-react";
import { api, errorMessage } from "../../api/client";
import type { LogAnalysisData, LogAnalysisFinding, ResultPoint } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { formatDateTime, relativeTime } from "../../lib/format";
import { taskAppliesTo } from "../../lib/runSelection";
import { useToast } from "../../components/Toast";
import { useAuth } from "../../components/Auth";
import { EmptyState, ErrorBox, Section, Spinner } from "../../components/ui";
import type { TabProps } from "./ServerDetailPage";

export const SEVERITY_STYLE: Record<string, { label: string; cls: string; Icon: typeof Info }> = {
  ok: { label: "OK", cls: "bg-emerald-100 text-emerald-800 dark:bg-emerald-900/40 dark:text-emerald-300", Icon: CheckCircle2 },
  info: { label: "Info", cls: "bg-sky-100 text-sky-800 dark:bg-sky-900/40 dark:text-sky-300", Icon: Info },
  warning: { label: "Warning", cls: "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300", Icon: AlertTriangle },
  critical: { label: "Critical", cls: "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300", Icon: AlertOctagon },
};

export function SeverityBadge({ severity }: { severity: string }) {
  const s = SEVERITY_STYLE[severity] ?? SEVERITY_STYLE.warning;
  return (
    <span className={`inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium ${s.cls}`}>
      <s.Icon className="size-3.5" />
      {s.label}
    </span>
  );
}

function FindingCard({ f }: { f: LogAnalysisFinding }) {
  return (
    <li className="rounded-md border border-zinc-200 p-3 dark:border-zinc-800">
      <div className="flex flex-wrap items-center gap-2">
        <SeverityBadge severity={f.severity} />
        <span className="font-medium">{f.title}</span>
      </div>
      <p className="mt-1 text-sm text-zinc-700 dark:text-zinc-300">{f.description}</p>
      {f.evidence.length > 0 && (
        <pre className="mt-2 max-h-40 overflow-auto rounded bg-zinc-50 p-2 font-mono text-xs leading-5 whitespace-pre-wrap dark:bg-zinc-950">
          {f.evidence.join("\n")}
        </pre>
      )}
      {f.recommendation && (
        <p className="mt-2 text-sm">
          <span className="font-medium">Recommendation: </span>
          {f.recommendation}
        </p>
      )}
    </li>
  );
}

function AnalysisView({ p }: { p: ResultPoint<LogAnalysisData> }) {
  const d = p.data;
  const order = { critical: 0, warning: 1, info: 2 } as Record<string, number>;
  const findings = [...d.findings].sort((a, b) => (order[a.severity] ?? 3) - (order[b.severity] ?? 3));
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <SeverityBadge severity={d.severity} />
        <span className="text-sm text-zinc-500" title={formatDateTime(p.collected_at)}>
          analyzed {relativeTime(p.collected_at)} · last {d.period_hours} h
        </span>
      </div>
      <p className="text-sm">{d.summary || "–"}</p>
      {findings.length > 0 ? (
        <ul className="space-y-2">
          {findings.map((f, i) => (
            <FindingCard key={i} f={f} />
          ))}
        </ul>
      ) : (
        <p className="text-sm text-zinc-500">No findings.</p>
      )}
      <p className="text-xs text-zinc-500">
        {d.input_lines} line{d.input_lines === 1 ? "" : "s"} from {d.files.length} file{d.files.length === 1 ? "" : "s"}
        {d.files.length > 0 && ` (${d.files.join(", ")})`}
        {d.truncated && " – shortened to the size limit"} · {d.provider} / {d.model}
        {d.input_tokens != null && ` · tokens ${d.input_tokens} in / ${d.output_tokens ?? "?"} out`}
      </p>
    </div>
  );
}

/** LLM log analysis: latest verdict, history, run now. */
export function AnalysisTab({ serverId, detail }: TabProps) {
  const toast = useToast();
  const history = useAsync(() => api.results<LogAnalysisData>(serverId, "log_analysis", { limit: 30 }), [serverId]);
  const tasks = useAsync(() => api.listTasks(), []);
  const { can } = useAuth();
  // the LLM settings are admin only; others just don't see the hint
  const llm = useAsync(() => api.getLlmSettings(), [], { enabled: can("admin") });
  const [selected, setSelected] = useState<number | null>(null);
  const [running, setRunning] = useState(false);

  const analysisTasks = (tasks.data ?? []).filter((t) => t.kind === "log_analysis" && taskAppliesTo(t, detail.server));
  const items = [...(history.data ?? [])].reverse(); // newest first
  const shown = items.find((x) => x.id === selected) ?? items[0];

  const runNow = async () => {
    setRunning(true);
    try {
      const r = await api.runServer(serverId, analysisTasks.map((t) => t.id));
      toast.success(`Log analysis queued (${r.queued})`);
      window.setTimeout(() => void history.reload(), 5000);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRunning(false);
    }
  };

  const notConfigured = llm.data && !llm.data.enabled;
  return (
    <div className="space-y-4">
      {notConfigured && (
        <div className="flex items-start gap-2 rounded-md border border-violet-300 bg-violet-50 p-3 text-sm text-violet-900 dark:border-violet-700/60 dark:bg-violet-900/20 dark:text-violet-200">
          <Sparkles className="mt-0.5 size-4 shrink-0" />
          <span>
            LLM analysis is not enabled yet – configure a provider under{" "}
            <Link to="/settings" className="font-medium underline">
              Settings → LLM
            </Link>
            .
          </span>
        </div>
      )}
      <Section
        title={
          <span className="inline-flex items-center gap-1.5">
            <Sparkles className="size-4 text-violet-500" /> Log analysis
          </span>
        }
        actions={
          can("operator") && <button className="btn-primary" onClick={runNow} disabled={running || analysisTasks.length === 0 || !!notConfigured} title={analysisTasks.length === 0 ? "No log analysis task applies to this server" : undefined}>
            <Sparkles className="size-4" /> {running ? "Queuing…" : "Analyze now"}
          </button>
        }
      >
        {history.error && <ErrorBox error={history.error} onRetry={() => void history.reload()} />}
        {history.loading && <Spinner />}
        {history.data && items.length === 0 && (
          <EmptyState title="No analysis yet">
            Collected log files (task “Log files”) can be analyzed by the configured LLM for suspicious or erroneous behavior.
          </EmptyState>
        )}
        {shown && <AnalysisView p={shown} />}
      </Section>
      {items.length > 1 && (
        <Section title="History">
          <ul className="divide-y divide-zinc-100 dark:divide-zinc-800">
            {items.map((x) => (
              <li key={x.id}>
                <button
                  type="button"
                  className={`flex w-full items-center gap-3 px-2 py-2 text-left text-sm hover:bg-zinc-50 dark:hover:bg-zinc-800/60 ${shown?.id === x.id ? "bg-zinc-50 dark:bg-zinc-800/60" : ""}`}
                  onClick={() => setSelected(x.id)}
                >
                  <SeverityBadge severity={x.data.severity} />
                  <span className="w-32 shrink-0 text-xs text-zinc-500" title={formatDateTime(x.collected_at)}>
                    {relativeTime(x.collected_at)}
                  </span>
                  <span className="truncate">{x.data.summary}</span>
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}
    </div>
  );
}
