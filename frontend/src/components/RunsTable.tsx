import { useState } from "react";
import type { TaskRun } from "../api/types";
import { formatDateTime, formatMs, relativeTime } from "../lib/format";
import { RunOutputModal } from "./RunOutputModal";
import { RunStatusBadge } from "./ui";

/** Table of task runs; clicking a row opens its output. */
export function RunsTable({ runs, showServer = true, showTask = true }: { runs: TaskRun[]; showServer?: boolean; showTask?: boolean }) {
  const [open, setOpen] = useState<number | null>(null);
  return (
    <>
      <div className="overflow-x-auto">
        <table className="table-base">
          <thead>
            <tr>
              <th>Status</th>
              {showTask && <th>Task</th>}
              {showServer && <th>Server</th>}
              <th>Started</th>
              <th>By</th>
              <th className="text-right">Duration</th>
              <th>Error</th>
            </tr>
          </thead>
          <tbody>
            {runs.map((r) => (
              <tr key={r.id} className="cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50" onClick={() => setOpen(r.id)} title="Show output">
                <td>
                  <RunStatusBadge status={r.status} />
                </td>
                {showTask && (
                  <td>
                    <div className="font-medium">{r.task_name}</div>
                    <div className="text-xs text-zinc-500">{r.kind}</div>
                  </td>
                )}
                {showServer && <td>{r.server_name}</td>}
                <td className="whitespace-nowrap" title={formatDateTime(r.started_at)}>
                  {relativeTime(r.started_at)}
                </td>
                <td className="text-xs text-zinc-500" title={r.triggered_by ? `started by ${r.triggered_by}` : "scheduler or automatic follow-up"}>
                  {r.triggered_by ?? "auto"}
                </td>
                <td className="tabular text-right">{formatMs(r.duration_ms)}</td>
                <td className="max-w-xs truncate text-xs text-red-700 dark:text-red-400" title={r.error ?? undefined}>
                  {r.error ?? ""}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <RunOutputModal runId={open} onClose={() => setOpen(null)} />
    </>
  );
}
