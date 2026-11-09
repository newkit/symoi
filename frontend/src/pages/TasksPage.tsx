import { useEffect, useMemo, useState, type FormEvent } from "react";
import { AlertTriangle, History, Pencil, Play, Plus, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Server, Task, TaskInput, TaskKind, TaskKindInfo, TaskParamSpec } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { DEFAULT_SETTINGS, useThresholds } from "../lib/settings";
import { formatDateTime, formatDuration, relativeTime } from "../lib/format";
import { formToParams, paramsToForm, type ParamFormValues } from "../lib/params";
import { ConfirmDialog, Modal } from "../components/Modal";
import { useToast } from "../components/Toast";
import { EmptyState, ErrorBox, PageHeader, RunStatusBadge, Spinner, Toggle } from "../components/ui";
import { RunsTable } from "../components/RunsTable";
import { PlaybookViewer } from "../components/PlaybookViewer";

function ParamInput({ spec, value, error, onChange }: { spec: TaskParamSpec; value: string | boolean; error?: string; onChange: (v: string | boolean) => void }) {
  const id = `p-${spec.key}`;
  if (spec.type === "boolean") {
    return <Toggle checked={value === true} onChange={onChange} label={spec.label} help={spec.help} />;
  }
  return (
    <div>
      <label className="label" htmlFor={id}>
        {spec.label}
      </label>
      {spec.type === "string_list" ? (
        <textarea id={id} className="input font-mono" rows={4} value={String(value)} onChange={(e) => onChange(e.target.value)} placeholder="One entry per line" />
      ) : (
        <input
          id={id}
          className="input"
          type={spec.type === "number" ? "number" : "text"}
          step="any"
          value={String(value)}
          onChange={(e) => onChange(e.target.value)}
          placeholder={spec.default !== null && spec.default !== undefined ? String(spec.default) : ""}
        />
      )}
      {error && <p className="mt-1 text-xs text-red-600">{error}</p>}
      {spec.help && <p className="help">{spec.help}</p>}
      {spec.type === "string_list" && <p className="help">One entry per line.</p>}
    </div>
  );
}

interface FormState {
  name: string;
  kind: TaskKind | "";
  description: string;
  params: ParamFormValues;
  server_ids: number[];
  periodic: boolean;
  interval: string;
  enabled: boolean;
}

function TaskFormModal({
  open,
  task,
  kinds,
  servers,
  defaultInterval,
  onClose,
  onSaved,
}: {
  open: boolean;
  task: Task | null;
  kinds: TaskKindInfo[];
  servers: Server[];
  defaultInterval: number;
  onClose: () => void;
  onSaved: () => void;
}) {
  const toast = useToast();
  const init = (): FormState => {
    const kind = task?.kind ?? "";
    const info = kinds.find((k) => k.kind === kind);
    return {
      name: task?.name ?? "",
      kind,
      description: task?.description ?? "",
      params: info ? paramsToForm(info.params, task?.parameters) : {},
      server_ids: task?.server_ids ?? [],
      periodic: task?.periodic ?? true,
      interval: task?.interval_seconds != null ? String(task.interval_seconds) : "",
      enabled: task?.enabled ?? true,
    };
  };
  const [f, setF] = useState<FormState>(init);
  const [error, setError] = useState<string | null>(null);
  const [paramErrors, setParamErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) {
      setF(init());
      setError(null);
      setParamErrors({});
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, task, kinds]);

  const info = kinds.find((k) => k.kind === f.kind);
  const set = <K extends keyof FormState>(k: K, v: FormState[K]) => setF((x) => ({ ...x, [k]: v }));

  const changeKind = (kind: TaskKind | "") => {
    const ki = kinds.find((k) => k.kind === kind);
    setF((x) => ({
      ...x,
      kind,
      // keep existing parameters when switching back to the task's saved kind
      params: ki ? paramsToForm(ki.params, task && task.kind === kind ? task.parameters : null) : {},
      name: x.name || (ki ? ki.label : ""),
      // new tasks: periodic by default, except actions that change the server
      periodic: task ? x.periodic : ki?.category !== "action",
    }));
    setParamErrors({});
  };

  const toggleServer = (id: number) => set("server_ids", f.server_ids.includes(id) ? f.server_ids.filter((x) => x !== id) : [...f.server_ids, id]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!f.name.trim()) return setError("Name is required");
    if (!f.kind || !info) return setError("Select a task kind");
    let interval: number | null = null;
    if (f.interval.trim() !== "") {
      const n = Number(f.interval);
      if (!Number.isInteger(n) || n < 30) return setError("Interval must be a whole number of seconds ≥ 30 (or empty for the default)");
      interval = n;
    }
    const { params, errors } = formToParams(info.params, f.params);
    setParamErrors(errors);
    if (Object.keys(errors).length) return setError("Please fix the parameter errors");
    const body: TaskInput = {
      name: f.name.trim(),
      kind: f.kind,
      description: f.description,
      parameters: params,
      server_ids: f.server_ids,
      periodic: f.periodic,
      interval_seconds: interval,
      enabled: f.enabled,
    };
    setSaving(true);
    setError(null);
    try {
      if (task) await api.updateTask(task.id, body);
      else await api.createTask(body);
      toast.success(task ? `Task "${body.name}" updated` : `Task "${body.name}" created`);
      onSaved();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const health = kinds.filter((k) => k.category === "health");
  const status = kinds.filter((k) => k.category === "status");
  const actions = kinds.filter((k) => k.category === "action");

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={task ? `Edit task ${task.name}` : "Add task"}
      size="lg"
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={onClose} disabled={saving}>
            Cancel
          </button>
          <button type="submit" form="task-form" className="btn-primary" disabled={saving}>
            {saving ? "Saving…" : task ? "Save" : "Create task"}
          </button>
        </>
      }
    >
      <form id="task-form" onSubmit={submit} className="space-y-4">
        {error && <ErrorBox error={error} />}
        <div className="grid gap-4 sm:grid-cols-2">
          <div>
            <label className="label" htmlFor="t-kind">
              Kind
            </label>
            <select id="t-kind" className="input" value={f.kind} onChange={(e) => changeKind(e.target.value as TaskKind | "")}>
              <option value="">– select –</option>
              {health.length > 0 && (
                <optgroup label="Health">
                  {health.map((k) => (
                    <option key={k.kind} value={k.kind}>
                      {k.label}
                    </option>
                  ))}
                </optgroup>
              )}
              {status.length > 0 && (
                <optgroup label="Status">
                  {status.map((k) => (
                    <option key={k.kind} value={k.kind}>
                      {k.label}
                    </option>
                  ))}
                </optgroup>
              )}
              {actions.length > 0 && (
                <optgroup label="Actions (change the server)">
                  {actions.map((k) => (
                    <option key={k.kind} value={k.kind}>
                      {k.label}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          </div>
          <div>
            <label className="label" htmlFor="t-name">
              Name
            </label>
            <input id="t-name" className="input" value={f.name} onChange={(e) => set("name", e.target.value)} required />
          </div>
        </div>
        {info && (
          <div className="rounded-md bg-zinc-50 p-3 text-sm dark:bg-zinc-800/50">
            <div className="text-zinc-700 dark:text-zinc-300">{info.description}</div>
            <div className="mt-1 text-xs text-zinc-500">
              Playbook: <code className="font-mono">{info.playbook}</code> · category {info.category}
            </div>
            <PlaybookViewer kind={info.kind} playbook={info.playbook} />
          </div>
        )}
        {info?.category === "action" && (
          <div className="flex items-start gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-700/60 dark:bg-amber-900/20 dark:text-amber-200">
            <AlertTriangle className="mt-0.5 size-4 shrink-0" />
            <span>
              This task <strong>changes the server</strong>. It is never part of “run all”; run it from the server page
              (Run tasks) or here. Only enable “Run periodically” if unattended changes are intended.
            </span>
          </div>
        )}
        <div>
          <label className="label" htmlFor="t-desc">
            Description
          </label>
          <input id="t-desc" className="input" value={f.description} onChange={(e) => set("description", e.target.value)} />
        </div>

        {info && info.params.length > 0 && (
          <fieldset className="space-y-3 rounded-md border border-zinc-200 p-3 dark:border-zinc-800">
            <legend className="px-1 text-sm font-semibold">Parameters</legend>
            {info.params.map((p) => (
              <ParamInput key={p.key} spec={p} value={f.params[p.key] ?? ""} error={paramErrors[p.key]} onChange={(v) => set("params", { ...f.params, [p.key]: v })} />
            ))}
          </fieldset>
        )}

        <fieldset>
          <legend className="label">Target servers</legend>
          <p className="help mb-2 mt-0">{f.server_ids.length === 0 ? "None selected – the task runs on all servers." : `${f.server_ids.length} selected`}</p>
          {servers.length === 0 ? (
            <div className="text-sm text-zinc-500">No servers configured yet.</div>
          ) : (
            <div className="grid max-h-48 gap-1 overflow-auto rounded-md border border-zinc-200 p-2 sm:grid-cols-2 dark:border-zinc-800">
              {servers.map((s) => (
                <label key={s.id} className="flex cursor-pointer items-center gap-2 rounded px-1.5 py-1 text-sm hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                  <input type="checkbox" className="size-4 accent-blue-600" checked={f.server_ids.includes(s.id)} onChange={() => toggleServer(s.id)} />
                  <span className="truncate">{s.name}</span>
                  <span className="truncate text-xs text-zinc-500">{s.hostname}</span>
                </label>
              ))}
            </div>
          )}
          {f.server_ids.length > 0 && (
            <button type="button" className="mt-1 text-xs text-blue-600 hover:underline dark:text-blue-400" onClick={() => set("server_ids", [])}>
              Clear selection (all servers)
            </button>
          )}
        </fieldset>

        <div className="grid gap-4 sm:grid-cols-2">
          <div className="space-y-3">
            <Toggle checked={f.periodic} onChange={(v) => set("periodic", v)} label="Run periodically" help="Otherwise the task only runs when triggered manually." />
            <Toggle checked={f.enabled} onChange={(v) => set("enabled", v)} label="Enabled" />
          </div>
          <div>
            <label className="label" htmlFor="t-int">
              Interval (seconds)
            </label>
            <input
              id="t-int"
              className="input"
              type="number"
              min={30}
              step={1}
              value={f.interval}
              disabled={!f.periodic}
              onChange={(e) => set("interval", e.target.value)}
              placeholder={`${defaultInterval} (default)`}
            />
            <p className="help">Empty = use the default from settings ({formatDuration(defaultInterval)}). Minimum 30 s.</p>
          </div>
        </div>
        <button type="submit" className="hidden" />
      </form>
    </Modal>
  );
}

export function TasksPage() {
  const tasks = useAsync(() => api.listTasks(), [], { refreshMs: 15_000 });
  const kinds = useAsync(() => api.listTaskKinds(), []);
  const servers = useAsync(() => api.listServers(), []);
  const settings = useThresholds();
  const toast = useToast();
  const [editing, setEditing] = useState<Task | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [deleting, setDeleting] = useState<Task | null>(null);
  const [busy, setBusy] = useState(false);
  const [runsFor, setRunsFor] = useState<Task | null>(null);
  const [runningIds, setRunningIds] = useState<Set<number>>(new Set());

  const kindMap = useMemo(() => new Map((kinds.data ?? []).map((k) => [k.kind, k])), [kinds.data]);
  const serverMap = useMemo(() => new Map((servers.data ?? []).map((s) => [s.id, s.name])), [servers.data]);
  const serverList = useMemo(() => [...(servers.data ?? [])].sort((a, b) => a.name.localeCompare(b.name)), [servers.data]);
  const list = useMemo(() => [...(tasks.data ?? [])].sort((a, b) => a.name.localeCompare(b.name)), [tasks.data]);

  const runNow = async (t: Task) => {
    setRunningIds((s) => new Set(s).add(t.id));
    try {
      const r = await api.runTask(t.id, null);
      toast.success(`"${t.name}": queued ${r.queued} run${r.queued === 1 ? "" : "s"}`);
      window.setTimeout(() => void tasks.reload(), 2000);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRunningIds((s) => {
        const n = new Set(s);
        n.delete(t.id);
        return n;
      });
    }
  };

  const doDelete = async () => {
    if (!deleting) return;
    setBusy(true);
    try {
      await api.deleteTask(deleting.id);
      toast.success(`Task "${deleting.name}" deleted`);
      setDeleting(null);
      void tasks.reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const openNew = () => {
    setEditing(null);
    setFormOpen(true);
  };

  const err = tasks.error ?? kinds.error ?? servers.error;

  return (
    <div>
      <PageHeader
        title="Tasks"
        subtitle="Data collection jobs (Ansible playbooks) run against your servers"
        actions={
          <button className="btn-primary" onClick={openNew} disabled={!kinds.data}>
            <Plus className="size-4" /> Add task
          </button>
        }
      />
      {err && (
        <div className="mb-4">
          <ErrorBox
            error={err}
            onRetry={() => {
              void tasks.reload();
              void kinds.reload();
              void servers.reload();
            }}
          />
        </div>
      )}
      {tasks.loading && <Spinner />}
      {tasks.data && list.length === 0 && (
        <div className="card">
          <EmptyState title="No tasks configured">
            <button className="btn-primary mt-2" onClick={openNew} disabled={!kinds.data}>
              <Plus className="size-4" /> Create a task
            </button>
          </EmptyState>
        </div>
      )}
      {list.length > 0 && (
        <div className="card overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Task</th>
                <th>Targets</th>
                <th>Schedule</th>
                <th>Last run</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {list.map((t) => {
                const k = kindMap.get(t.kind);
                const targets = t.server_ids.length === 0 ? "All servers" : t.server_ids.map((id) => serverMap.get(id) ?? `#${id}`).join(", ");
                return (
                  <tr key={t.id} className={t.enabled ? "" : "opacity-60"}>
                    <td>
                      <div className="flex items-center gap-2 font-medium">
                        {t.name}
                        {!t.enabled && <span className="rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
                      </div>
                      <div className="text-xs text-zinc-500">
                        {k?.label ?? t.kind}
                        {k ? ` · ${k.playbook}` : ""}
                        {t.description ? ` · ${t.description}` : ""}
                      </div>
                    </td>
                    <td className="max-w-xs truncate text-xs" title={targets}>
                      {targets}
                    </td>
                    <td className="text-xs whitespace-nowrap">
                      {t.periodic ? (
                        <>
                          every {formatDuration(t.effective_interval_seconds)}
                          {t.interval_seconds === null && <span className="text-zinc-500"> (default)</span>}
                        </>
                      ) : (
                        <span className="text-zinc-500">manual only</span>
                      )}
                    </td>
                    <td className="whitespace-nowrap">
                      {t.last_run ? (
                        <div className="flex items-center gap-2">
                          <RunStatusBadge status={t.last_run.status} />
                          <span className="text-xs text-zinc-500" title={formatDateTime(t.last_run.started_at)}>
                            {relativeTime(t.last_run.started_at)}
                          </span>
                        </div>
                      ) : (
                        <span className="text-xs text-zinc-500">never</span>
                      )}
                    </td>
                    <td>
                      <div className="flex items-center justify-end gap-1">
                        <button className="btn-ghost px-2" onClick={() => runNow(t)} disabled={runningIds.has(t.id)} title="Run now on all target servers">
                          <Play className="size-4" />
                          <span className="hidden lg:inline">Run now</span>
                        </button>
                        <button className="btn-ghost px-2" onClick={() => setRunsFor(t)} title="Recent runs">
                          <History className="size-4" />
                        </button>
                        <button
                          className="btn-ghost px-2"
                          onClick={() => {
                            setEditing(t);
                            setFormOpen(true);
                          }}
                          title="Edit"
                        >
                          <Pencil className="size-4" />
                        </button>
                        <button className="btn-ghost px-2 text-red-600 dark:text-red-400" onClick={() => setDeleting(t)} title="Delete">
                          <Trash2 className="size-4" />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <TaskFormModal
        open={formOpen}
        task={editing}
        kinds={kinds.data ?? []}
        servers={serverList}
        defaultInterval={settings.default_interval_seconds ?? DEFAULT_SETTINGS.default_interval_seconds}
        onClose={() => setFormOpen(false)}
        onSaved={() => {
          setFormOpen(false);
          void tasks.reload();
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        title="Delete task"
        message={
          <>
            Delete task <strong>{deleting?.name}</strong>? It will no longer be scheduled.
          </>
        }
        busy={busy}
        onConfirm={doDelete}
        onClose={() => setDeleting(null)}
      />
      <TaskRunsModal task={runsFor} onClose={() => setRunsFor(null)} />
    </div>
  );
}

function TaskRunsModal({ task, onClose }: { task: Task | null; onClose: () => void }) {
  const res = useAsync(() => api.listRuns({ task_id: task!.id, limit: 50 }), [task?.id], { enabled: task !== null, refreshMs: 10_000 });
  return (
    <Modal open={task !== null} onClose={onClose} title={`Recent runs: ${task?.name ?? ""}`} size="xl">
      {res.loading && <Spinner />}
      {res.error && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
      {res.data && res.data.length === 0 && <EmptyState title="No runs yet" />}
      {res.data && res.data.length > 0 && <RunsTable runs={res.data} showTask={false} />}
    </Modal>
  );
}
