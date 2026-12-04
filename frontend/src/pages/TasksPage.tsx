import { lazy, Suspense, useEffect, useMemo, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { AlertTriangle, History, Pencil, Play, Plus, Sparkles, Trash2 } from "lucide-react";
import { useAuth } from "../components/Auth";
import { api, errorMessage } from "../api/client";
import type { Group, Server, Task, TaskGroup, TaskInput, TaskKind, TaskKindInfo, TaskParamSpec } from "../api/types";
import { GROUP_ORDER, groupLabel, includedImplicitly, setServerTarget, targetReason, targetsSummary, taskAppliesTo } from "../lib/runSelection";
import { useAsync } from "../lib/useAsync";
import { DEFAULT_SETTINGS, useThresholds } from "../lib/settings";
import { formatDateTime, formatDuration, relativeTime } from "../lib/format";
import { formToParams, paramsToForm, type ParamFormValues } from "../lib/params";
import { ConfirmDialog, Modal } from "../components/Modal";
import { useToast } from "../components/Toast";
import { EmptyState, ErrorBox, PageHeader, RunStatusBadge, Spinner, Toggle } from "../components/ui";
import { RunsTable } from "../components/RunsTable";
import { CUSTOM_PLAYBOOK_EXAMPLE, sameText } from "../lib/playbooks";

// CodeMirror is large: load the editor only when a playbook is shown
const PlaybookEditor = lazy(() => import("../components/PlaybookEditor").then((m) => ({ default: m.PlaybookEditor })));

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
  all_servers: boolean;
  server_ids: number[];
  group_ids: number[];
  excluded_server_ids: number[];
  periodic: boolean;
  interval: string;
  enabled: boolean;
  /** the task's playbook as edited (copy of the built-in one or custom) */
  playbook: string;
}

/** Playbook editor of the task dialog: copy of the built-in playbook or a custom one. */
function PlaybookSection({
  kind,
  value,
  onChange,
  builtin,
  builtinName,
  canEdit,
  error,
  check,
  onCheck,
}: {
  kind: TaskKind;
  value: string;
  onChange: (v: string) => void;
  builtin: string | null;
  builtinName: string | null;
  canEdit: boolean;
  error: string | null;
  check: { ok: boolean; message: string } | "pending" | null;
  onCheck: () => void;
}) {
  const custom = kind === "custom";
  const modified = !custom && builtin !== null && !sameText(builtin, value);
  return (
    <div>
      <div className="mb-1 flex flex-wrap items-center justify-between gap-2">
        <span className="label mb-0 flex items-center gap-2">
          Playbook
          {!custom && builtin !== null && (
            <span className={`rounded px-1.5 py-0.5 text-[10px] font-medium uppercase ${modified ? "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300" : "bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400"}`}>
              {modified ? "modified copy" : `built-in ${builtinName ?? ""}`}
            </span>
          )}
        </span>
        <span className="flex items-center gap-3 text-xs">
          {custom && !value.trim() && canEdit && (
            <button type="button" className="text-blue-600 hover:underline dark:text-blue-400" onClick={() => onChange(CUSTOM_PLAYBOOK_EXAMPLE)}>
              Insert example
            </button>
          )}
          {modified && canEdit && (
            <button type="button" className="text-blue-600 hover:underline dark:text-blue-400" onClick={() => builtin !== null && onChange(builtin)}>
              Reset to built-in
            </button>
          )}
          <button type="button" className="inline-flex items-center gap-1 text-blue-600 hover:underline disabled:opacity-50 dark:text-blue-400" onClick={onCheck} disabled={check === "pending" || !value.trim()}>
            {check === "pending" ? "Checking…" : "Check syntax"}
          </button>
        </span>
      </div>
      {error && <ErrorBox error={error} />}
      {!custom && builtin === null && !error && !value ? (
        <div className="text-sm text-zinc-500">Loading the built-in playbook…</div>
      ) : (
        <Suspense fallback={<div className="text-sm text-zinc-500">Loading editor…</div>}>
          <PlaybookEditor value={value} onChange={onChange} readOnly={!canEdit} placeholder={custom ? "Write your Ansible playbook here (YAML) – or insert the example." : undefined} />
        </Suspense>
      )}
      {check && check !== "pending" && (
        <pre className={`mt-1 whitespace-pre-wrap break-words font-sans text-xs ${check.ok ? "text-emerald-700 dark:text-emerald-400" : "text-red-600 dark:text-red-400"}`}>{check.message}</pre>
      )}
      <p className="help">
        {!canEdit
          ? "Editing playbooks is disabled on this installation (backend.custom_playbooks in config.yaml)."
          : custom
            ? "The playbook must write a JSON object to {{ output_file }} on the controller (copy … delegate_to: localhost). Optional keys “status” (ok / warning / critical) and “message” set the server status; everything else is shown in the server’s Custom tab."
            : "Edits are stored with this task; an unchanged copy keeps following the built-in playbook. The result must keep the structure of the built-in one. Helper scripts (files/…) are available."}{" "}
        {canEdit && "Playbooks run with the privileges of Symoi – also on this host (delegate_to: localhost)."}
      </p>
    </div>
  );
}

function TaskFormModal({
  open,
  task,
  kinds,
  servers,
  groups,
  defaultInterval,
  onClose,
  onSaved,
}: {
  open: boolean;
  task: Task | null;
  kinds: TaskKindInfo[];
  servers: Server[];
  groups: Group[];
  defaultInterval: number;
  onClose: () => void;
  onSaved: () => void;
}) {
  const toast = useToast();
  const init = (): FormState => {
    // new tasks start as a custom playbook with an empty editor
    const kind: TaskKind | "" = task?.kind ?? (kinds.some((k) => k.kind === "custom") ? "custom" : "");
    const info = kinds.find((k) => k.kind === kind);
    return {
      name: task?.name ?? "",
      kind,
      description: task?.description ?? "",
      params: info ? paramsToForm(info.params, task?.parameters) : {},
      all_servers: task?.all_servers ?? true,
      server_ids: task?.server_ids ?? [],
      group_ids: task?.group_ids ?? [],
      excluded_server_ids: task?.excluded_server_ids ?? [],
      periodic: task?.periodic ?? true,
      interval: task?.interval_seconds != null ? String(task.interval_seconds) : "",
      enabled: task?.enabled ?? true,
      playbook: task?.playbook ?? "",
    };
  };
  const [f, setF] = useState<FormState>(init);
  const [error, setError] = useState<string | null>(null);
  const [paramErrors, setParamErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  // built-in playbook of the selected kind (to show "modified" and reset)
  const [builtin, setBuiltin] = useState<{ kind: TaskKind; content: string } | null>(null);
  const [pbError, setPbError] = useState<string | null>(null);
  const [check, setCheck] = useState<{ ok: boolean; message: string } | "pending" | null>(null);
  const version = useAsync(() => api.version(), []);
  const canEdit = version.data?.features?.custom_playbooks !== false;

  /** Load the built-in playbook of `kind`; `fill` = put a copy into the editor. */
  const loadBuiltin = async (kind: TaskKind, fill: boolean) => {
    setPbError(null);
    try {
      const src = await api.getPlaybook(kind);
      setBuiltin({ kind, content: src.content });
      if (fill) setF((x) => (x.kind === kind ? { ...x, playbook: src.content } : x));
    } catch (e) {
      setPbError(errorMessage(e));
    }
  };

  useEffect(() => {
    if (!open) return;
    const st = init();
    setF(st);
    setError(null);
    setParamErrors({});
    setCheck(null);
    setBuiltin(null);
    const ki = kinds.find((k) => k.kind === st.kind);
    // a task without its own playbook shows a copy of the built-in one
    if (ki?.playbook) void loadBuiltin(ki.kind, !task?.playbook);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, task, kinds]);

  const info = kinds.find((k) => k.kind === f.kind);
  const set = <K extends keyof FormState>(k: K, v: FormState[K]) => setF((x) => ({ ...x, [k]: v }));

  const changeKind = (kind: TaskKind | "") => {
    const ki = kinds.find((k) => k.kind === kind);
    const edited = f.playbook.trim() !== "" && !(builtin && builtin.kind === f.kind && sameText(builtin.content, f.playbook));
    if (ki?.playbook) {
      // a copy of the built-in playbook – unless the user wants to keep their edits
      if (!edited || window.confirm("Replace the edited playbook with the built-in playbook of this kind?")) {
        setF((x) => ({ ...x, playbook: "" }));
        void loadBuiltin(ki.kind, true);
      } else {
        void loadBuiltin(ki.kind, false);
      }
    } else if (kind !== "custom") {
      setBuiltin(null);
    }
    setCheck(null);
    setF((x) => ({
      ...x,
      kind,
      // keep existing parameters when switching back to the task's saved kind
      params: ki ? paramsToForm(ki.params, task && task.kind === kind ? task.parameters : null) : {},
      name: x.name || (ki ? ki.label : ""),
      // new tasks: periodic by default only for monitoring (maintenance changes
      // servers, analysis calls an LLM)
      periodic: task ? x.periodic : (ki?.group ?? "monitoring") === "monitoring",
    }));
    setParamErrors({});
  };

  // the same logic as the task list of a server (setServerTarget): checked = the task runs there
  const toggleServer = (s: Server) => setF((x) => setServerTarget(x, s, !taskAppliesTo(x, s)));
  const toggleGroup = (id: number) => set("group_ids", f.group_ids.includes(id) ? f.group_ids.filter((x) => x !== id) : [...f.group_ids, id]);
  const groupName = (id: number) => groups.find((g) => g.id === id)?.name ?? `#${id}`;
  const serverName = (id: number) => servers.find((s) => s.id === id)?.name ?? `#${id}`;
  const runsOn = servers.filter((s) => taskAppliesTo(f, s)).length;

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
      all_servers: f.all_servers,
      server_ids: f.server_ids,
      group_ids: f.group_ids,
      // exclusions only matter for servers that are still included implicitly
      excluded_server_ids: f.excluded_server_ids.filter((id) => {
        const s = servers.find((x) => x.id === id);
        return !s || includedImplicitly(f, s);
      }),
      periodic: f.periodic,
      interval_seconds: interval,
      enabled: f.enabled,
      // the backend stores an unchanged copy of the built-in playbook as "built-in"
      ...(info.playbook || f.kind === "custom" ? { playbook: f.playbook } : {}),
    };
    if (f.kind === "custom" && !f.playbook.trim()) return setError("The playbook is empty");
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

  const kindGroups: { label: string; kinds: TaskKindInfo[] }[] = [
    { label: "Own playbook", kinds: kinds.filter((k) => k.category === "custom") },
    { label: "Monitoring – health", kinds: kinds.filter((k) => k.category === "health") },
    { label: "Monitoring – status", kinds: kinds.filter((k) => k.category === "status") },
    { label: "Maintenance (changes the server)", kinds: kinds.filter((k) => k.group === "maintenance") },
    { label: "Analyze (LLM)", kinds: kinds.filter((k) => k.group === "analyze") },
  ];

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
              {kindGroups
                .filter((g) => g.kinds.length > 0)
                .map((g) => (
                  <optgroup key={g.label} label={g.label}>
                    {g.kinds.map((k) => (
                      <option key={k.kind} value={k.kind}>
                        {k.label}
                      </option>
                    ))}
                  </optgroup>
                ))}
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
            {(info.requires ?? []).length > 0 && (
              <div className="mt-1 text-xs text-zinc-500">
                Runs only on servers with {info.requires.join(" or ")}
                {info.requires.join() === "linux" ? "" : " (detected by the OS information task)"} – other servers are skipped.
              </div>
            )}
            <div className="mt-1 text-xs text-zinc-500">
              {info.playbook ? (
                <>
                  Playbook: <code className="font-mono">{info.playbook}</code>
                </>
              ) : (
                "Runs inside the backend – no playbook, no connection to the server"
              )}{" "}
              · {groupLabel(info.group)}
            </div>
          </div>
        )}
        {info && (info.playbook || info.kind === "custom") && (
          <PlaybookSection
            kind={info.kind}
            value={f.playbook}
            onChange={(v) => {
              set("playbook", v);
              setCheck(null);
            }}
            builtin={builtin && builtin.kind === info.kind ? builtin.content : null}
            builtinName={info.playbook}
            canEdit={canEdit}
            error={pbError}
            check={check}
            onCheck={async () => {
              setCheck("pending");
              try {
                setCheck(await api.checkPlaybook(f.playbook));
              } catch (e) {
                setCheck({ ok: false, message: errorMessage(e) });
              }
            }}
          />
        )}
        {info?.group === "analyze" && (
          <div className="flex items-start gap-2 rounded-md border border-violet-300 bg-violet-50 p-3 text-sm text-violet-900 dark:border-violet-700/60 dark:bg-violet-900/20 dark:text-violet-200">
            <Sparkles className="mt-0.5 size-4 shrink-0" />
            <span>
              Uses the LLM configured under{" "}
              <Link to="/settings" className="font-medium underline">
                Settings → LLM
              </Link>{" "}
              and the log files collected by the “Log files” task. Collected log lines are sent to the LLM provider.
            </span>
          </div>
        )}
        {info?.changes_server && (
          <div className="flex items-start gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-700/60 dark:bg-amber-900/20 dark:text-amber-200">
            <AlertTriangle className="mt-0.5 size-4 shrink-0" />
            <span>
              This task <strong>changes the server</strong>. It only runs when selected explicitly (Run tasks on a server or
              group, or Run now here) and asks for confirmation. Only enable “Run periodically” if unattended changes are intended.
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
          <legend className="label">Targets</legend>
          <p className="help mb-2 mt-0">
            {targetsSummary(f, groupName, serverName)} – runs on {runsOn} of {servers.length} server{servers.length === 1 ? "" : "s"}.
            {info && (info.requires ?? []).length > 0 && " Servers without the required capability are skipped."}
          </p>
          <div className="mb-2">
            <Toggle checked={f.all_servers} onChange={(v) => set("all_servers", v)} label="All servers" help="Also servers added later. Single servers can still be excluded below." />
          </div>
          {groups.length > 0 && (
            <>
              <div className="mb-1 text-xs font-medium text-zinc-500">Server groups</div>
              <div className="mb-2 flex flex-wrap gap-1.5">
                {groups.map((g) => (
                  <label
                    key={g.id}
                    className={`flex cursor-pointer items-center gap-1.5 rounded-full border px-2.5 py-1 text-sm ${
                      f.group_ids.includes(g.id) ? "border-blue-500 bg-blue-50 dark:bg-blue-950/40" : "border-zinc-200 dark:border-zinc-700"
                    }`}
                  >
                    <input type="checkbox" className="size-3.5 accent-blue-600" checked={f.group_ids.includes(g.id)} onChange={() => toggleGroup(g.id)} />
                    {g.name}
                    <span className="text-xs text-zinc-500">({g.server_ids.length})</span>
                  </label>
                ))}
              </div>
            </>
          )}
          <div className="mb-1 text-xs font-medium text-zinc-500">Servers</div>
          {servers.length === 0 ? (
            <div className="text-sm text-zinc-500">No servers configured yet.</div>
          ) : (
            <div className="grid max-h-48 gap-1 overflow-auto rounded-md border border-zinc-200 p-2 sm:grid-cols-2 dark:border-zinc-800">
              {servers.map((s) => {
                const reason = targetReason(f, s, groupName);
                return (
                  <label key={s.id} className="flex cursor-pointer items-center gap-2 rounded px-1.5 py-1 text-sm hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                    <input type="checkbox" className="size-4 accent-blue-600" checked={taskAppliesTo(f, s)} onChange={() => toggleServer(s)} />
                    <span className="truncate">{s.name}</span>
                    {reason && reason !== "selected" && (
                      <span className={`truncate text-xs ${reason === "excluded" ? "text-amber-600 dark:text-amber-400" : "text-zinc-500"}`}>{reason === "excluded" ? "excluded" : `via ${reason}`}</span>
                    )}
                  </label>
                );
              })}
            </div>
          )}
          <p className="help">Unchecking a server that is included via “All servers” or a group excludes it. The same selection can be changed per server in its Tasks tab.</p>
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
  const groups = useAsync(() => api.listGroups(), []);
  const [filter, setFilter] = useState<TaskGroup | "all">("all");
  const [confirmRun, setConfirmRun] = useState<Task | null>(null);
  const settings = useThresholds();
  const toast = useToast();
  const [editing, setEditing] = useState<Task | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [deleting, setDeleting] = useState<Task | null>(null);
  const [busy, setBusy] = useState(false);
  const [runsFor, setRunsFor] = useState<Task | null>(null);
  const [runningIds, setRunningIds] = useState<Set<number>>(new Set());
  const [params, setParams] = useSearchParams();
  const { can } = useAuth();
  const isAdmin = can("admin");

  // deep link: /tasks?edit=<id> (e.g. from a server's Tasks tab)
  useEffect(() => {
    const id = Number(params.get("edit"));
    if (!id || !tasks.data) return;
    const t = tasks.data.find((x) => x.id === id);
    if (t) {
      setEditing(t);
      setFormOpen(true);
    }
    setParams({}, { replace: true });
  }, [params, tasks.data, setParams]);

  const kindMap = useMemo(() => new Map((kinds.data ?? []).map((k) => [k.kind, k])), [kinds.data]);
  const serverMap = useMemo(() => new Map((servers.data ?? []).map((s) => [s.id, s.name])), [servers.data]);
  const serverList = useMemo(() => [...(servers.data ?? [])].sort((a, b) => a.name.localeCompare(b.name)), [servers.data]);
  const groupMap = useMemo(() => new Map((groups.data ?? []).map((g) => [g.id, g.name])), [groups.data]);
  const groupOrder = (t: Task) => GROUP_ORDER.findIndex((g) => g.id === (kindMap.get(t.kind)?.group ?? "monitoring"));
  const list = useMemo(
    () =>
      [...(tasks.data ?? [])]
        .filter((t) => filter === "all" || (kindMap.get(t.kind)?.group ?? "monitoring") === filter)
        .sort((a, b) => groupOrder(a) - groupOrder(b) || a.name.localeCompare(b.name)),
    [tasks.data, filter, kindMap],
  );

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

  const err = tasks.error ?? kinds.error ?? servers.error ?? groups.error;

  return (
    <div>
      <PageHeader
        title="Tasks"
        subtitle="Monitoring, maintenance and analysis jobs for your servers and server groups"
        actions={
          isAdmin && (
            <button className="btn-primary" onClick={openNew} disabled={!kinds.data}>
              <Plus className="size-4" /> Add task
            </button>
          )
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
      <div className="mb-3 flex flex-wrap gap-1.5">
        {([{ id: "all", label: "All" }, ...GROUP_ORDER] as { id: TaskGroup | "all"; label: string }[]).map((g) => (
          <button
            key={g.id}
            type="button"
            className={`rounded-full px-3 py-1 text-sm ${filter === g.id ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900" : "bg-zinc-100 text-zinc-700 hover:bg-zinc-200 dark:bg-zinc-800 dark:text-zinc-300"}`}
            onClick={() => setFilter(g.id)}
          >
            {g.label}
          </button>
        ))}
      </div>
      {tasks.loading && <Spinner />}
      {tasks.data && list.length === 0 && (
        <div className="card">
          <EmptyState title="No tasks configured">
            {isAdmin && (
              <button className="btn-primary mt-2" onClick={openNew} disabled={!kinds.data}>
                <Plus className="size-4" /> Create a task
              </button>
            )}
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
                const targets = targetsSummary(
                  t,
                  (id) => groupMap.get(id) ?? `#${id}`,
                  (id) => serverMap.get(id) ?? `#${id}`,
                );
                return (
                  <tr key={t.id} className={t.enabled ? "" : "opacity-60"}>
                    <td>
                      <div className="flex items-center gap-2 font-medium">
                        {t.name}
                        {!t.enabled && <span className="rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
                        {t.playbook !== null && t.kind !== "custom" && (
                          <span className="rounded bg-amber-100 px-1.5 py-0.5 text-[10px] uppercase text-amber-800 dark:bg-amber-900/40 dark:text-amber-300" title="Runs an edited copy of the built-in playbook">
                            own playbook
                          </span>
                        )}
                      </div>
                      <div className="text-xs text-zinc-500">
                        {k ? groupLabel(k.group) : ""} · {k?.label ?? t.kind}
                        {k?.playbook ? ` · ${k.playbook}` : ""}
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
                        {can("operator") && (
                          <button
                            className="btn-ghost px-2"
                            onClick={() => (k?.changes_server ? setConfirmRun(t) : void runNow(t))}
                            disabled={runningIds.has(t.id)}
                            title="Run now on all target servers"
                          >
                            <Play className="size-4" />
                            <span className="hidden lg:inline">Run now</span>
                          </button>
                        )}
                        <button className="btn-ghost px-2" onClick={() => setRunsFor(t)} title="Recent runs">
                          <History className="size-4" />
                        </button>
                        {isAdmin && (
                          <>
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
                          </>
                        )}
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
        groups={groups.data ?? []}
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
      <ConfirmDialog
        open={confirmRun !== null}
        title="Change the servers?"
        confirmLabel="Run"
        message={
          <>
            <strong>{confirmRun?.name}</strong> changes the server. Run it now on all its target servers?
          </>
        }
        onConfirm={() => {
          if (confirmRun) void runNow(confirmRun);
          setConfirmRun(null);
        }}
        onClose={() => setConfirmRun(null)}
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
