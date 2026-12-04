import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, Pencil, Sparkles } from "lucide-react";
import { api, errorMessage } from "../../api/client";
import type { Task } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { formatDuration, relativeTime } from "../../lib/format";
import { GROUP_ORDER, kindInfo, kindSupported, setServerTarget, targetReason, taskAppliesTo, taskGroup } from "../../lib/runSelection";
import { useToast } from "../../components/Toast";
import { useCan } from "../../components/Auth";
import { ErrorBox, RunStatusBadge, Section, Spinner } from "../../components/ui";
import type { TabProps } from "./ServerDetailPage";

/**
 * Which tasks run on this server. A checkbox changes the task's targets the
 * same way the task dialog does: an own entry for the server, or an exclusion
 * when the task runs on all servers / a group of the server.
 */
export function TasksTab({ detail }: TabProps) {
  const server = detail.server;
  const toast = useToast();
  const data = useAsync(() => Promise.all([api.listTasks(), api.listTaskKinds(), api.listGroups()]), [server.id]);
  const [overrides, setOverrides] = useState<Record<number, Task>>({});
  const [busy, setBusy] = useState<Set<number>>(new Set());
  const isAdmin = useCan("admin"); // assigning tasks changes the configuration

  const [allTasks, kinds, groups] = data.data ?? [[], [], []];
  const tasks = useMemo(() => allTasks.map((t) => overrides[t.id] ?? t), [allTasks, overrides]);
  const groupName = (id: number) => groups.find((g) => g.id === id)?.name ?? `#${id}`;
  const sections = GROUP_ORDER.map((g) => ({
    ...g,
    tasks: tasks.filter((t) => taskGroup(t, kinds) === g.id).sort((a, b) => a.name.localeCompare(b.name)),
  })).filter((g) => g.tasks.length > 0);

  const toggle = async (t: Task) => {
    const runs = !taskAppliesTo(t, server);
    setBusy((b) => new Set(b).add(t.id));
    setOverrides((o) => ({ ...o, [t.id]: setServerTarget(t, server, runs) })); // optimistic, same logic as the backend
    try {
      const saved = await api.setServerTask(server.id, t.id, runs);
      setOverrides((o) => ({ ...o, [t.id]: saved }));
      toast.success(`${t.name} ${runs ? "now runs" : "no longer runs"} on ${server.name}`);
    } catch (e) {
      setOverrides((o) => ({ ...o, [t.id]: t }));
      toast.error(errorMessage(e));
    } finally {
      setBusy((b) => {
        const n = new Set(b);
        n.delete(t.id);
        return n;
      });
    }
  };

  if (data.loading) return <Spinner />;
  if (data.error) return <ErrorBox error={data.error} onRetry={() => void data.reload()} />;
  const active = tasks.filter((t) => taskAppliesTo(t, server)).length;

  return (
    <div className="space-y-4">
      <p className="text-sm text-zinc-600 dark:text-zinc-400">
        {active} of {tasks.length} tasks are assigned to {server.name}. Changing a checkbox changes the task’s targets (the same as in the task
        dialog): servers included via “All servers” or a group are excluded instead of removed.
      </p>
      {sections.map((g) => (
        <Section key={g.id} title={`${g.label} – ${g.hint}`}>
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead>
                <tr>
                  <th className="w-10">Runs</th>
                  <th>Task</th>
                  <th>Assigned via</th>
                  <th>Schedule</th>
                  <th>Last run</th>
                  <th className="w-10" />
                </tr>
              </thead>
              <tbody>
                {g.tasks.map((t) => {
                  const info = kindInfo(t, kinds);
                  const applies = taskAppliesTo(t, server);
                  const supported = kindSupported(info, server.capabilities);
                  const reason = targetReason(t, server, groupName);
                  return (
                    <tr key={t.id} className={applies ? "" : "text-zinc-500"}>
                      <td>
                        <input
                          type="checkbox"
                          className="size-4 accent-blue-600"
                          checked={applies}
                          disabled={busy.has(t.id) || !isAdmin}
                          title={isAdmin ? undefined : "Only admins assign tasks"}
                          onChange={() => void toggle(t)}
                          aria-label={`Run ${t.name} on ${server.name}`}
                        />
                      </td>
                      <td>
                        <div className="flex items-center gap-1.5 font-medium">
                          {info?.changes_server && <AlertTriangle className="size-3.5 shrink-0 text-amber-500" aria-label="changes the server" />}
                          {g.id === "analyze" && <Sparkles className="size-3.5 shrink-0 text-violet-500" aria-label="LLM analysis" />}
                          {t.name}
                          {!t.enabled && <span className="rounded bg-zinc-200 px-1 text-[10px] uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
                        </div>
                        <div className="text-xs text-zinc-500">
                          {info?.label ?? t.kind}
                          {applies && !supported && (
                            <span className="ml-1 text-amber-600 dark:text-amber-400">
                              · skipped: needs {info?.requires.join(" or ")}
                              {server.capabilities == null ? " (capabilities not detected yet – run OS information)" : ""}
                            </span>
                          )}
                        </div>
                      </td>
                      <td className={`text-xs ${reason === "excluded" ? "text-amber-600 dark:text-amber-400" : ""}`}>{reason || "–"}</td>
                      <td className="text-xs">{t.periodic ? `every ${formatDuration(t.effective_interval_seconds)}` : "manual only"}</td>
                      <td className="text-xs">
                        {t.last_run ? (
                          <span className="inline-flex items-center gap-1.5">
                            <RunStatusBadge status={t.last_run.status} /> {relativeTime(t.last_run.started_at)}
                          </span>
                        ) : (
                          "–"
                        )}
                      </td>
                      <td>
                        {isAdmin && (
                          <Link className="btn-ghost p-1" to={`/tasks?edit=${t.id}`} title="Edit task (all targets, parameters, schedule)">
                            <Pencil className="size-3.5" />
                          </Link>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </Section>
      ))}
      <p className="help">“Last run” is the most recent run of the task on any server. Use “Run tasks” above to run tasks now.</p>
    </div>
  );
}
