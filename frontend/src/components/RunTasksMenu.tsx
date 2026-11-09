import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, ChevronDown, Play } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Task, TaskKindInfo } from "../api/types";
import { formatDuration } from "../lib/format";
import { CATEGORY_ORDER, applicableTasks, defaultSelection, selectedActions, taskCategory } from "../lib/runSelection";
import { ConfirmDialog } from "./Modal";
import { useToast } from "./Toast";
import { ErrorBox, Spinner } from "./ui";

/**
 * "Run tasks" dropdown on the server page: choose which tasks to run now.
 * Monitoring tasks are preselected; tasks that change the server (e.g. the
 * server update) must be selected explicitly and are confirmed first.
 */
export function RunTasksMenu({ serverId, serverName, onQueued }: { serverId: number; serverName: string; onQueued: () => void }) {
  const toast = useToast();
  const ref = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [kinds, setKinds] = useState<TaskKindInfo[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);

  // (re)load tasks whenever the menu is opened
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setError(null);
    Promise.all([api.listTasks(), api.listTaskKinds()])
      .then(([all, k]) => {
        if (cancelled) return;
        const mine = applicableTasks(all, serverId);
        setTasks(mine);
        setKinds(k);
        setSelected(defaultSelection(mine, k));
      })
      .catch((e) => !cancelled && setError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, [open, serverId]);

  useEffect(() => {
    if (!open || confirming) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      if (e instanceof KeyboardEvent ? e.key === "Escape" : !ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open, confirming]);

  const groups = useMemo(
    () => CATEGORY_ORDER.map((c) => ({ ...c, tasks: (tasks ?? []).filter((t) => taskCategory(t, kinds) === c.id) })).filter((g) => g.tasks.length > 0),
    [tasks, kinds],
  );
  const actions = tasks ? selectedActions(tasks, kinds, selected) : [];

  const toggle = (id: number) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const run = async () => {
    setRunning(true);
    try {
      const r = await api.runServer(serverId, [...selected]);
      toast.success(`Queued ${r.queued} task run${r.queued === 1 ? "" : "s"}${r.queued < selected.size ? " (others are already running)" : ""}`);
      setConfirming(false);
      setOpen(false);
      onQueued();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRunning(false);
    }
  };

  const start = () => (actions.length > 0 ? setConfirming(true) : void run());

  return (
    <div ref={ref} className="relative inline-block">
      <button type="button" className="btn-primary" onClick={() => setOpen((o) => !o)} aria-haspopup="dialog" aria-expanded={open}>
        <Play className="size-4" /> Run tasks <ChevronDown className="size-3.5" />
      </button>
      {open && (
        <div role="dialog" aria-label="Select tasks to run" className="absolute right-0 z-30 mt-1 w-80 rounded-md border border-zinc-200 bg-white text-sm shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {error && (
            <div className="p-3">
              <ErrorBox error={error} />
            </div>
          )}
          {!error && !tasks && (
            <div className="p-3">
              <Spinner label="Loading tasks…" />
            </div>
          )}
          {tasks && tasks.length === 0 && <div className="p-3 text-zinc-500">No tasks are assigned to this server.</div>}
          {tasks && tasks.length > 0 && (
            <>
              <div className="flex items-center justify-between gap-2 border-b border-zinc-200 px-3 py-2 text-xs dark:border-zinc-700">
                <span className="font-medium text-zinc-600 dark:text-zinc-300">Run on {serverName}</span>
                <span className="flex gap-2">
                  <button type="button" className="text-sky-700 hover:underline dark:text-sky-300" onClick={() => setSelected(defaultSelection(tasks, kinds))}>
                    Monitoring
                  </button>
                  <button type="button" className="text-sky-700 hover:underline dark:text-sky-300" onClick={() => setSelected(new Set())}>
                    None
                  </button>
                </span>
              </div>
              <div className="max-h-80 overflow-y-auto py-1">
                {groups.map((g) => (
                  <fieldset key={g.id} className="px-3 py-1">
                    <legend className="py-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-400">{g.label}</legend>
                    {g.tasks.map((t) => (
                      <label key={t.id} className="flex cursor-pointer items-start gap-2 rounded px-1 py-1 hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                        <input type="checkbox" className="mt-0.5" checked={selected.has(t.id)} onChange={() => toggle(t.id)} />
                        <span className="min-w-0 flex-1">
                          <span className="flex items-center gap-1">
                            {g.id === "action" && <AlertTriangle className="size-3.5 shrink-0 text-amber-500" aria-label="changes the server" />}
                            <span className="truncate">{t.name}</span>
                            {!t.enabled && <span className="rounded bg-zinc-200 px-1 text-[10px] uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
                          </span>
                          <span className="block text-xs text-zinc-500">{t.periodic ? `every ${formatDuration(t.effective_interval_seconds)}` : "manual only"}</span>
                        </span>
                      </label>
                    ))}
                  </fieldset>
                ))}
              </div>
              <div className="flex items-center justify-end gap-2 border-t border-zinc-200 px-3 py-2 dark:border-zinc-700">
                <button type="button" className="btn-secondary" onClick={() => setOpen(false)}>
                  Cancel
                </button>
                <button type="button" className="btn-primary" onClick={start} disabled={selected.size === 0 || running}>
                  {running ? "Queuing…" : `Run ${selected.size} task${selected.size === 1 ? "" : "s"}`}
                </button>
              </div>
            </>
          )}
        </div>
      )}
      <ConfirmDialog
        open={confirming}
        title="Change the server?"
        confirmLabel="Run"
        busy={running}
        message={
          <div className="space-y-2">
            <p>
              The selection contains task{actions.length === 1 ? "" : "s"} that change <strong>{serverName}</strong>:
            </p>
            <ul className="list-disc pl-5">
              {actions.map((t) => (
                <li key={t.id}>
                  <strong>{t.name}</strong>
                  {t.kind === "upgrade" && (
                    <>
                      {" "}
                      – installs all outstanding package updates
                      {t.parameters.autoremove === true ? ", removes unneeded packages" : ""}
                      {t.parameters.reboot_if_required === true ? " and reboots the server if required" : ""}
                    </>
                  )}
                </li>
              ))}
            </ul>
            <p>Continue?</p>
          </div>
        }
        onConfirm={() => void run()}
        onClose={() => setConfirming(false)}
      />
    </div>
  );
}
