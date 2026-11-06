import { useEffect } from "react";
import { api } from "../api/client";
import { useAsync } from "../lib/useAsync";
import { formatDateTime, formatMs } from "../lib/format";
import { Modal } from "./Modal";
import { ErrorBox, RunStatusBadge, Spinner } from "./ui";

export function RunOutputModal({ runId, onClose }: { runId: number | null; onClose: () => void }) {
  const res = useAsync(() => api.getRun(runId as number), [runId], {
    enabled: runId !== null,
  });
  const d = res.data;
  const running = d?.status === "running";
  const { reload } = res;
  // poll only while the run is still in progress
  useEffect(() => {
    if (!running) return;
    const t = window.setInterval(() => void reload(), 3000);
    return () => window.clearInterval(t);
  }, [running, reload]);
  return (
    <Modal open={runId !== null} onClose={onClose} title={d ? `${d.task_name} on ${d.server_name}` : "Task run"} size="xl">
      {res.loading && <Spinner />}
      {res.error && !d && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
      {d && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
            <RunStatusBadge status={d.status} />
            <span className="text-zinc-500">kind {d.kind}</span>
            <span className="text-zinc-500">started {formatDateTime(d.started_at)}</span>
            {d.finished_at && <span className="text-zinc-500">finished {formatDateTime(d.finished_at)}</span>}
            <span className="text-zinc-500">duration {formatMs(d.duration_ms)}</span>
          </div>
          {d.error && <ErrorBox error={d.error} />}
          <pre className="max-h-[60vh] overflow-auto rounded-md bg-zinc-950 p-3 font-mono text-xs leading-5 whitespace-pre-wrap break-all text-zinc-100">
            {d.output || "(no output)"}
          </pre>
        </div>
      )}
    </Modal>
  );
}
