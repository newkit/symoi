import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { BellOff, Clock, RefreshCw, Server as ServerIcon } from "lucide-react";
import { api } from "../api/client";
import type { ServerStatus, StatusColor } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { useThresholds } from "../lib/settings";
import { useServerStatus } from "../lib/statusPoll";
import { formatNumber, formatPercent, relativeTime } from "../lib/format";
import { levelToStatus, metricLevel, statusRank, statusStyle } from "../lib/status";
import { MUTE_ALL, muteCategoryLabel, mutedUntilLabel } from "../lib/mute";
import { EmptyState, ErrorBox, IssueList, PageHeader, Spinner, StatusIcon, StatusLight } from "../components/ui";
import type { Settings } from "../api/types";

const FILTERS: (StatusColor | "all")[] = ["all", "red", "yellow", "green", "unknown"];

function Metric({ label, value, status }: { label: string; value: string; status?: StatusColor }) {
  const warnish = status === "red" || status === "yellow";
  return (
    <div className="min-w-0">
      <div className="truncate text-[11px] font-medium uppercase tracking-wide text-zinc-400">{label}</div>
      <div className="tabular flex items-center gap-1 text-sm font-semibold">
        {warnish && status && (
          <span className={status === "red" ? "text-status-critical" : "text-amber-500"}>
            <StatusIcon status={status} className="size-3.5" />
          </span>
        )}
        {value}
      </div>
    </div>
  );
}

function ServerCard({ s, t }: { s: ServerStatus; t: Settings }) {
  const st = statusStyle(s.status);
  const sum = s.summary;
  const net: StatusColor = sum.network_reachable === null ? "unknown" : sum.network_reachable ? "green" : "red";
  const updates = (sum.upgradable_count ?? 0) + (sum.removable_count ?? 0);
  return (
    <Link
      to={`/servers/${s.server.id}`}
      className={`card group flex flex-col gap-3 border-l-4 p-4 transition hover:shadow-md hover:ring-1 hover:ring-blue-500/40 ${st.border}`}
    >
      <div className="flex items-start gap-3">
        <StatusLight status={s.status} />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <h2 className="truncate text-base font-semibold group-hover:text-blue-700 dark:group-hover:text-blue-300">{s.server.name}</h2>
            {!s.server.enabled && <span className="rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] font-medium uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
            {s.mutes.length > 0 && (
              <span
                className="inline-flex items-center gap-0.5 rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] font-medium uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400"
                title={s.mutes.map((m) => `${muteCategoryLabel(m.category)} muted ${mutedUntilLabel(m)}`).join("\n")}
              >
                <BellOff className="size-3" /> {s.mutes.some((m) => m.category === MUTE_ALL) ? "muted" : `${s.mutes.length} muted`}
              </span>
            )}
          </div>
          <div className="truncate text-xs text-zinc-500 dark:text-zinc-400">
            {s.server.hostname}
            {sum.os ? ` · ${sum.os}` : ""}
          </div>
          <div className="mt-0.5 flex items-center gap-1 text-xs text-zinc-500 dark:text-zinc-400">
            <Clock className="size-3" />
            <span>{st.label}</span>
            <span>·</span>
            <span title={s.last_contact ?? undefined}>contact {relativeTime(s.last_contact)}</span>
          </div>
        </div>
      </div>
      <div className="grid grid-cols-4 gap-x-3 gap-y-2 border-t border-zinc-100 pt-3 dark:border-zinc-800">
        <Metric label="Load/core" value={formatNumber(sum.cpu_load_per_core)} status={levelToStatus(metricLevel(sum.cpu_load_per_core, t.cpu_load_warn, t.cpu_load_crit))} />
        <Metric label="Memory" value={formatPercent(sum.mem_used_percent, 0)} status={levelToStatus(metricLevel(sum.mem_used_percent, t.memory_warn, t.memory_crit))} />
        <Metric label="Disk max" value={formatPercent(sum.disk_max_used_percent, 0)} status={levelToStatus(metricLevel(sum.disk_max_used_percent, t.disk_warn, t.disk_crit))} />
        <Metric label="IO" value={formatPercent(sum.io_pressure_pct, 1)} status={levelToStatus(metricLevel(sum.io_pressure_pct, t.io_pressure_warn, t.io_pressure_crit))} />
        <Metric label="Network" value={sum.network_reachable === null ? "–" : sum.network_reachable ? "OK" : "Down"} status={net} />
        <Metric label="Updates" value={sum.upgradable_count === null && sum.removable_count === null ? "–" : String(updates)} status={updates > 0 ? "yellow" : undefined} />
        <Metric label="Log err" value={sum.log_errors === null ? "–" : String(sum.log_errors)} status={(sum.log_errors ?? 0) > 0 ? "yellow" : undefined} />
        <Metric label="Log warn" value={sum.log_warnings === null ? "–" : String(sum.log_warnings)} />
      </div>
      {s.issues.length > 0 && (
        <div className="border-t border-zinc-100 pt-3 dark:border-zinc-800">
          <IssueList issues={s.issues.slice(0, 4)} compact />
          {s.issues.length > 4 && <div className="mt-1 text-xs text-zinc-500">+{s.issues.length - 4} more</div>}
        </div>
      )}
    </Link>
  );
}

export function StatusPage() {
  const res = useServerStatus(15_000);
  const t = useThresholds();
  const groups = useAsync(() => api.listGroups(), []);
  const [filter, setFilter] = useState<StatusColor | "all">("all");
  const [group, setGroup] = useState<number | "all">("all");

  // status counts follow the group filter
  const inGroup = useMemo(
    () => (res.data ?? []).filter((s) => group === "all" || s.server.group_ids.includes(group)),
    [res.data, group],
  );
  const counts = useMemo(() => {
    const c: Record<StatusColor, number> = { green: 0, yellow: 0, red: 0, unknown: 0 };
    for (const s of inGroup) c[s.status]++;
    return c;
  }, [inGroup]);

  const list = useMemo(
    () =>
      inGroup
        .filter((s) => filter === "all" || s.status === filter)
        .sort((a, b) => statusRank(a.status) - statusRank(b.status) || a.server.name.localeCompare(b.server.name)),
    [inGroup, filter],
  );

  return (
    <div>
      <PageHeader
        title="Status"
        subtitle="Overview of all monitored servers · refreshes every 15 s"
        actions={
          <button className="btn-secondary" onClick={() => void res.reload()} disabled={res.refreshing}>
            <RefreshCw className={`size-4 ${res.refreshing ? "animate-spin" : ""}`} />
            Refresh
          </button>
        }
      />
      {res.data && res.data.length > 0 && (
        <div className="mb-5 flex flex-wrap gap-2">
          {FILTERS.map((f) => {
            const n = f === "all" ? inGroup.length : counts[f];
            const active = filter === f;
            return (
              <button
                key={f}
                onClick={() => setFilter(f)}
                aria-pressed={active}
                className={`inline-flex items-center gap-2 rounded-full border px-3 py-1 text-sm transition-colors ${
                  active
                    ? "border-zinc-900 bg-zinc-900 text-white dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-900"
                    : "border-zinc-300 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800"
                }`}
              >
                {f !== "all" && <span className={`size-2.5 rounded-full ${statusStyle(f).dot}`} />}
                {f === "all" ? "All" : statusStyle(f).label}
                <span className="tabular font-semibold">{n}</span>
              </button>
            );
          })}
          {(groups.data?.length ?? 0) > 0 && (
            <select
              className="input ml-auto w-auto py-1 text-sm"
              value={group}
              onChange={(e) => setGroup(e.target.value === "all" ? "all" : Number(e.target.value))}
              aria-label="Filter by server group"
            >
              <option value="all">All groups</option>
              {groups.data!.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name} ({g.server_ids.length})
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      {res.error && (
        <div className="mb-4">
          <ErrorBox error={res.error} onRetry={() => void res.reload()} />
        </div>
      )}
      {res.loading && <Spinner />}
      {res.data && res.data.length === 0 && (
        <EmptyState title="No servers yet" icon={<ServerIcon className="size-8 text-zinc-300 dark:text-zinc-600" />}>
          <Link to="/servers" className="text-blue-600 hover:underline dark:text-blue-400">
            Add your first server
          </Link>{" "}
          to start monitoring.
        </EmptyState>
      )}
      {res.data && res.data.length > 0 && list.length === 0 && <EmptyState title={group === "all" ? "No servers with this status" : "No matching servers in this group"} />}
      <div className={`grid gap-4 sm:grid-cols-2 xl:grid-cols-3 ${res.refreshing && res.data ? "opacity-90" : ""}`}>
        {list.map((s) => (
          <ServerCard key={s.server.id} s={s} t={t} />
        ))}
      </div>
    </div>
  );
}
