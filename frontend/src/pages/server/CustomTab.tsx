import { Link } from "react-router-dom";
import { Pencil } from "lucide-react";
import { EmptyState, Section } from "../../components/ui";
import { formatDateTime, relativeTime } from "../../lib/format";
import type { TabProps } from "./ServerDetailPage";

const STATUS_CLS: Record<string, string> = {
  ok: "bg-emerald-100 text-emerald-800 dark:bg-emerald-900/40 dark:text-emerald-300",
  warning: "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300",
  critical: "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300",
};

/** Latest result of every custom-playbook task running on the server. */
export function CustomTab({ detail }: TabProps) {
  if (detail.custom.length === 0)
    return (
      <Section>
        <EmptyState title="No custom playbook results yet">Create a task of kind “Custom playbook” that targets this server and run it.</EmptyState>
      </Section>
    );
  return (
    <div className="space-y-4">
      {detail.custom.map((c) => {
        const { status, message, ...rest } = c.data as { status?: unknown; message?: unknown } & Record<string, unknown>;
        const st = typeof status === "string" ? status.toLowerCase() : null;
        return (
          <Section
            key={c.task_id}
            title={
              <span className="flex items-center gap-2">
                {c.task_name}
                {st && <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${STATUS_CLS[st] ?? "bg-zinc-100 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300"}`}>{st}</span>}
                <span className="text-xs font-normal text-zinc-500" title={formatDateTime(c.collected_at)}>
                  · {relativeTime(c.collected_at)}
                </span>
                <Link className="btn-ghost ml-auto p-1" to={`/tasks?edit=${c.task_id}`} title="Edit task and playbook">
                  <Pencil className="size-3.5" />
                </Link>
              </span>
            }
          >
            {typeof message === "string" && <p className="mb-2 text-sm">{message}</p>}
            {Object.keys(rest).length > 0 && (
              <pre className="max-h-96 overflow-auto rounded-md bg-zinc-50 p-3 font-mono text-xs dark:bg-zinc-950">{JSON.stringify(rest, null, 2)}</pre>
            )}
          </Section>
        );
      })}
    </div>
  );
}
