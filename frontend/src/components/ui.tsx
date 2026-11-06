import type { ReactNode } from "react";
import { AlertCircle, AlertTriangle, BellOff, CheckCircle2, HelpCircle, Inbox, Loader2, XCircle } from "lucide-react";
import type { Issue, RunStatus, StatusColor } from "../api/types";
import { levelFill, metricLevel, runStatusStyle, statusStyle } from "../lib/status";
import { formatPercent } from "../lib/format";

export function StatusIcon({ status, className = "size-4" }: { status: StatusColor; className?: string }) {
  switch (status) {
    case "green":
      return <CheckCircle2 className={className} aria-hidden />;
    case "yellow":
      return <AlertTriangle className={className} aria-hidden />;
    case "red":
      return <XCircle className={className} aria-hidden />;
    default:
      return <HelpCircle className={className} aria-hidden />;
  }
}

/** Status indicator: color + icon + label (never color alone). */
export function StatusBadge({ status, label }: { status: StatusColor; label?: string }) {
  const s = statusStyle(status);
  return (
    <span className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium ring-1 ring-inset ${s.badge}`}>
      <StatusIcon status={status} className="size-3.5" />
      {label ?? s.label}
    </span>
  );
}

/** Big round status light with icon. */
export function StatusLight({ status, size = "lg" }: { status: StatusColor; size?: "md" | "lg" }) {
  const s = statusStyle(status);
  const dim = size === "lg" ? "size-12" : "size-9";
  const icon = size === "lg" ? "size-6" : "size-5";
  return (
    <span
      className={`inline-flex shrink-0 items-center justify-center rounded-full ${dim} ${s.dot} ${status === "yellow" ? "text-zinc-900" : "text-white"} shadow-inner ring-4 ring-white dark:ring-zinc-900`}
      title={s.label}
      aria-label={`Status: ${s.label}`}
      role="img"
    >
      <StatusIcon status={status} className={icon} />
    </span>
  );
}

export function RunStatusBadge({ status }: { status: RunStatus }) {
  const s = runStatusStyle(status);
  return (
    <span className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium ring-1 ring-inset ${s.badge}`}>
      {status === "running" && <Loader2 className="size-3 animate-spin" />}
      {status === "success" && <CheckCircle2 className="size-3" />}
      {status === "failed" && <XCircle className="size-3" />}
      {s.label}
    </span>
  );
}

export function Spinner({ label = "Loading…" }: { label?: string }) {
  return (
    <div className="flex items-center justify-center gap-2 py-10 text-sm text-zinc-500">
      <Loader2 className="size-4 animate-spin" />
      {label}
    </div>
  );
}

export function EmptyState({ title, children, icon }: { title: string; children?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 py-10 text-center text-sm text-zinc-500 dark:text-zinc-400">
      {icon ?? <Inbox className="size-8 text-zinc-300 dark:text-zinc-600" />}
      <div className="font-medium text-zinc-700 dark:text-zinc-300">{title}</div>
      {children && <div className="max-w-md">{children}</div>}
    </div>
  );
}

export function ErrorBox({ error, onRetry }: { error: string; onRetry?: () => void }) {
  return (
    <div className="flex items-start gap-2 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-200" role="alert">
      <AlertCircle className="mt-0.5 size-4 shrink-0" />
      <div className="flex-1 break-words">{error}</div>
      {onRetry && (
        <button className="text-xs font-medium underline" onClick={onRetry}>
          Retry
        </button>
      )}
    </div>
  );
}

/** Horizontal usage meter; the fill carries severity, the track is a lighter step. */
export function UsageBar({ percent, warn, crit, showLabel = true }: { percent: number | null | undefined; warn: number; crit: number; showLabel?: boolean }) {
  const lvl = metricLevel(percent, warn, crit);
  const p = Math.max(0, Math.min(100, percent ?? 0));
  return (
    <div className="flex items-center gap-2">
      <div className="h-2 min-w-16 flex-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800" role="meter" aria-valuenow={p} aria-valuemin={0} aria-valuemax={100}>
        <div className={`h-full rounded-full ${levelFill(lvl)}`} style={{ width: `${p}%` }} />
      </div>
      {showLabel && <span className="tabular w-12 text-right text-xs text-zinc-600 dark:text-zinc-400">{formatPercent(percent, 0)}</span>}
    </div>
  );
}

export function IssueList({ issues, compact, actions }: { issues: Issue[]; compact?: boolean; actions?: (issue: Issue) => ReactNode }) {
  if (issues.length === 0) return compact ? null : <div className="text-sm text-zinc-500">No issues.</div>;
  // active before muted, criticals first
  const rank = (i: Issue) => (i.muted ? 2 : 0) + (i.severity === "critical" ? 0 : 1);
  const sorted = [...issues].sort((a, b) => rank(a) - rank(b));
  return (
    <ul className="space-y-1">
      {sorted.map((i, idx) => (
        <li key={idx} className={`flex items-start gap-1.5 text-sm ${i.muted ? "opacity-55" : ""}`}>
          {i.severity === "critical" ? (
            <XCircle className="mt-0.5 size-4 shrink-0 text-status-critical" aria-label="critical" />
          ) : (
            <AlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-500" aria-label="warning" />
          )}
          <span className="min-w-0 break-words">
            <span className="mr-1 text-xs font-medium uppercase text-zinc-400">{i.category.replace("_", " ")}</span>
            {i.message}
            {i.muted && (
              <span className="ml-1.5 inline-flex items-center gap-0.5 rounded bg-zinc-200 px-1 text-[10px] font-medium uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">
                <BellOff className="size-2.5" /> muted
              </span>
            )}
          </span>
          {actions && <span className="ml-auto shrink-0">{actions(i)}</span>}
        </li>
      ))}
    </ul>
  );
}

export function PageHeader({ title, subtitle, actions }: { title: ReactNode; subtitle?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-6 flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h1 className="text-xl font-semibold tracking-tight">{title}</h1>
        {subtitle && <div className="mt-0.5 text-sm text-zinc-500 dark:text-zinc-400">{subtitle}</div>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </div>
  );
}

export function Section({ title, actions, children, className = "" }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`card p-4 ${className}`}>
      {(title || actions) && (
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          {title && <h2 className="text-sm font-semibold text-zinc-800 dark:text-zinc-200">{title}</h2>}
          {actions}
        </div>
      )}
      {children}
    </section>
  );
}

/** Stat tile: label · value · optional sub-line. Clickable when onClick is given. */
export function StatTile({
  label,
  value,
  sub,
  status,
  onClick,
}: {
  label: string;
  value: ReactNode;
  sub?: ReactNode;
  status?: StatusColor;
  onClick?: () => void;
}) {
  const s = status ? statusStyle(status) : null;
  const inner = (
    <>
      <div className="flex items-center justify-between gap-2 text-xs font-medium text-zinc-500 dark:text-zinc-400">
        <span>{label}</span>
        {status && status !== "green" && status !== "unknown" && <StatusBadge status={status} />}
      </div>
      <div className="mt-1 text-2xl font-semibold">{value}</div>
      {sub && <div className="mt-0.5 truncate text-xs text-zinc-500 dark:text-zinc-400">{sub}</div>}
    </>
  );
  const cls = `card border-l-4 p-3 text-left ${s ? s.border : "border-l-transparent"}`;
  return onClick ? (
    <button className={`${cls} transition hover:shadow-md hover:ring-1 hover:ring-blue-500/40`} onClick={onClick}>
      {inner}
    </button>
  ) : (
    <div className={cls}>{inner}</div>
  );
}

export function Toggle({ checked, onChange, label, help, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: ReactNode; help?: ReactNode; disabled?: boolean }) {
  return (
    <label className={`flex items-start gap-2 text-sm ${disabled ? "opacity-60" : "cursor-pointer"}`}>
      <input type="checkbox" className="mt-0.5 size-4 accent-blue-600" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <span className="font-medium text-zinc-800 dark:text-zinc-200">{label}</span>
        {help && <span className="block text-xs text-zinc-500 dark:text-zinc-400">{help}</span>}
      </span>
    </label>
  );
}

export function Tabs<T extends string>({ tabs, value, onChange }: { tabs: { id: T; label: ReactNode }[]; value: T; onChange: (v: T) => void }) {
  return (
    <div className="-mx-1 mb-4 flex gap-1 overflow-x-auto border-b border-zinc-200 px-1 dark:border-zinc-800" role="tablist">
      {tabs.map((t) => (
        <button
          key={t.id}
          role="tab"
          aria-selected={value === t.id}
          onClick={() => onChange(t.id)}
          className={`-mb-px shrink-0 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition-colors ${
            value === t.id
              ? "border-blue-600 text-blue-700 dark:border-blue-400 dark:text-blue-300"
              : "border-transparent text-zinc-500 hover:border-zinc-300 hover:text-zinc-800 dark:text-zinc-400 dark:hover:text-zinc-200"
          }`}
        >
          {t.label}
        </button>
      ))}
    </div>
  );
}
