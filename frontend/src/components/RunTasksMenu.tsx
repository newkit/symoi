import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, ChevronDown, Play, Sparkles } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Group, Server, Task, TaskKindInfo } from "../api/types";
import { formatDuration } from "../lib/format";
import { placeMenu, type Placement } from "../lib/popover";
import { GROUP_ORDER, applicableTasks, defaultSelection, effectiveActions, kindInfo, runOverrides, selectGroup, selectedActions, taskGroup } from "../lib/runSelection";
import { ConfirmDialog } from "./Modal";
import { useToast } from "./Toast";
import { ErrorBox, Spinner } from "./ui";

export type RunTarget =
  | { type: "server"; server: Server }
  | { type: "group"; group: Group; servers: Server[] };

function targetName(t: RunTarget): string {
  return t.type === "server" ? t.server.name : `group ${t.group.name}`;
}

/** What a task that changes the server will do (for the confirmation). */
function actionDescription(t: Task): string {
  if (t.kind === "release_upgrade") {
    const target = String(t.parameters.target_release ?? "").trim();
    return `runs the checks first; only if none of them reports an error: upgrades to ${target ? `release ${target}` : "the next distribution release"} and reboots the server – make sure a backup or snapshot exists`;
  }
  if (t.kind === "upgrade") {
    return `installs all outstanding package updates${t.parameters.autoremove === true ? ", removes unneeded packages" : ""}${
      t.parameters.reboot_if_required === true ? " and reboots if required" : ""
    }`;
  }
  if (t.kind === "autoremove") return `removes packages that are no longer needed${t.parameters.purge === true ? " including their configuration files" : ""}`;
  if (t.kind === "cleanup") {
    if (t.parameters.dry_run === true) return "only reports what could be freed (dry run)";
    const parts = [
      t.parameters.package_cache !== false && "clears the package cache",
      Number(t.parameters.journal_days ?? 30) > 0 && `removes journal entries older than ${t.parameters.journal_days ?? 30} days`,
      Number(t.parameters.tmp_days ?? 10) > 0 && `deletes files in /tmp and /var/tmp unused for ${t.parameters.tmp_days ?? 10} days`,
    ].filter(Boolean);
    return parts.length ? parts.join(", ") : "nothing (all steps disabled)";
  }
  if (t.kind === "reboot") return t.parameters.only_if_required === true ? "reboots the server if a reboot is required" : "reboots the server";
  return "changes the server";
}

/**
 * "Run tasks" dropdown for a server or a server group. Monitoring tasks are
 * preselected; maintenance (changes the server) and analysis tasks must be
 * selected explicitly – maintenance is confirmed first.
 */
export function RunTasksMenu({ target, onQueued, compact = false }: { target: RunTarget; onQueued?: () => void; compact?: boolean }) {
  const toast = useToast();
  const ref = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<Placement | null>(null);
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [kinds, setKinds] = useState<TaskKindInfo[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [confirming, setConfirming] = useState(false);
  // release upgrade: check only (report, change nothing) unless switched off for this run
  const [checkOnly, setCheckOnly] = useState(true);
  const [running, setRunning] = useState(false);

  const servers = target.type === "server" ? [target.server] : target.servers.filter((s) => target.group.server_ids.includes(s.id));
  const serversKey = servers.map((s) => `${s.id}:${s.group_ids.join(",")}:${(s.capabilities ?? []).join(",")}`).join("|");

  // (re)load tasks whenever the menu is opened
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setError(null);
    Promise.all([api.listTasks(), api.listTaskKinds()])
      .then(([all, k]) => {
        if (cancelled) return;
        const mine = applicableTasks(all, servers, k);
        setTasks(mine);
        setKinds(k);
        setSelected(defaultSelection(mine, k));
        setCheckOnly(true);
      })
      .catch((e) => !cancelled && setError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, [open, serversKey]);

  useEffect(() => {
    if (!open || confirming) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      const inside = (n: Node) => !!ref.current?.contains(n) || !!menuRef.current?.contains(n);
      if (e instanceof KeyboardEvent ? e.key === "Escape" : !inside(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open, confirming]);

  // The menu is rendered in a portal with fixed positioning: inside the group
  // table (overflow-x-auto wrapper) an absolutely positioned menu was clipped
  // at the table's edge – for the last rows only its top line was visible.
  // Placed below the button, or above it when there is more room there;
  // follows scrolling, resizing and the menu's own size (tasks loading).
  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    const update = () => {
      const anchor = ref.current?.getBoundingClientRect();
      const m = menuRef.current;
      if (!anchor || !m) return;
      const p = placeMenu(anchor, { width: m.offsetWidth, height: m.scrollHeight }, { width: window.innerWidth, height: window.innerHeight });
      setPos((old) => (old && old.top === p.top && old.left === p.left && old.maxHeight === p.maxHeight ? old : p));
    };
    update();
    const ro = new ResizeObserver(update);
    if (menuRef.current) {
      ro.observe(menuRef.current);
      for (const c of menuRef.current.children) ro.observe(c);
    }
    window.addEventListener("scroll", update, true);
    window.addEventListener("resize", update);
    return () => {
      ro.disconnect();
      window.removeEventListener("scroll", update, true);
      window.removeEventListener("resize", update);
    };
  }, [open, tasks, error]);

  const groups = useMemo(
    () => GROUP_ORDER.map((g) => ({ ...g, tasks: (tasks ?? []).filter((t) => taskGroup(t, kinds) === g.id) })).filter((g) => g.tasks.length > 0),
    [tasks, kinds],
  );
  const actions = tasks ? effectiveActions(selectedActions(tasks, kinds, selected), checkOnly) : [];
  const overrides = tasks ? runOverrides(tasks, selected, checkOnly) : undefined;
  const analyzing = (tasks ?? []).some((t) => selected.has(t.id) && taskGroup(t, kinds) === "analyze");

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
      const ids = [...selected];
      if (target.type === "server") {
        const r = await api.runServer(target.server.id, ids, overrides);
        toast.success(`Queued ${r.queued} task run${r.queued === 1 ? "" : "s"}${r.queued < ids.length ? " (others are already running)" : ""}`);
      } else {
        const r = await api.runGroup(target.group.id, ids, overrides);
        toast.success(`Queued ${r.queued} task run${r.queued === 1 ? "" : "s"} on ${r.servers} server${r.servers === 1 ? "" : "s"}`);
      }
      setConfirming(false);
      setOpen(false);
      onQueued?.();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRunning(false);
    }
  };

  const start = () => (actions.length > 0 ? setConfirming(true) : void run());
  const empty = target.type === "group" && servers.length === 0;

  return (
    <div ref={ref} className="relative inline-block">
      <button
        type="button"
        className={compact ? "btn-secondary px-2 py-1 text-xs" : "btn-primary"}
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="dialog"
        aria-expanded={open}
        disabled={empty}
        title={empty ? "The group has no servers" : undefined}
      >
        <Play className={compact ? "size-3.5" : "size-4"} /> Run tasks <ChevronDown className="size-3.5" />
      </button>
      {open && createPortal(
        <div
          ref={menuRef}
          role="dialog"
          aria-label="Select tasks to run"
          className="fixed z-40 w-80 overflow-y-auto rounded-md border border-zinc-200 bg-white text-left text-sm shadow-lg dark:border-zinc-700 dark:bg-zinc-900"
          style={pos ? { top: pos.top, left: pos.left, maxHeight: pos.maxHeight } : { top: 0, left: 0, visibility: "hidden" }}
        >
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
          {tasks && tasks.length === 0 && <div className="p-3 text-zinc-500">No tasks apply to {targetName(target)}.</div>}
          {tasks && tasks.length > 0 && target.type === "server" && target.server.capabilities == null && (
            <p className="border-b border-zinc-200 px-3 py-2 text-xs text-zinc-500 dark:border-zinc-700">
              Server capabilities not detected yet – run “OS information” to unlock tasks like web server, Proxmox or firewall monitoring.
            </p>
          )}
          {tasks && tasks.length > 0 && (
            <>
              <div className="space-y-1.5 border-b border-zinc-200 px-3 py-2 text-xs dark:border-zinc-700">
                <div className="font-medium text-zinc-600 dark:text-zinc-300">
                  Run on {targetName(target)}
                  {target.type === "group" && ` (${servers.length} server${servers.length === 1 ? "" : "s"})`}
                </div>
                <div className="flex flex-wrap gap-x-3 gap-y-1">
                  {groups.map((g) => (
                    <button key={g.id} type="button" className="text-sky-700 hover:underline dark:text-sky-300" onClick={() => setSelected(selectGroup(tasks, kinds, g.id))} title={`Select all enabled ${g.label.toLowerCase()} tasks`}>
                      {g.label}
                    </button>
                  ))}
                  <button type="button" className="text-sky-700 hover:underline dark:text-sky-300" onClick={() => setSelected(new Set())}>
                    None
                  </button>
                </div>
              </div>
              <div className="max-h-80 overflow-y-auto py-1">
                {groups.map((g) => (
                  <fieldset key={g.id} className="px-3 py-1">
                    <legend className="py-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-400">
                      {g.label} <span className="font-normal normal-case tracking-normal">– {g.hint}</span>
                    </legend>
                    {g.tasks.map((t) => (
                      <Fragment key={t.id}>
                        <label className="flex cursor-pointer items-start gap-2 rounded px-1 py-1 hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                          <input type="checkbox" className="mt-0.5" checked={selected.has(t.id)} onChange={() => toggle(t.id)} />
                          <span className="min-w-0 flex-1">
                            <span className="flex items-center gap-1">
                              {kindInfo(t, kinds)?.changes_server && <AlertTriangle className="size-3.5 shrink-0 text-amber-500" aria-label="changes the server" />}
                              {g.id === "analyze" && <Sparkles className="size-3.5 shrink-0 text-violet-500" aria-label="LLM analysis" />}
                              <span className="truncate">{t.name}</span>
                              {!t.enabled && <span className="rounded bg-zinc-200 px-1 text-[10px] uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">disabled</span>}
                            </span>
                            <span className="block text-xs text-zinc-500">{t.periodic ? `every ${formatDuration(t.effective_interval_seconds)}` : "manual only"}</span>
                          </span>
                        </label>
                        {t.kind === "release_upgrade" && selected.has(t.id) && (
                          <div className="mb-1 ml-7 rounded border border-zinc-200 px-2 py-1.5 text-xs dark:border-zinc-700">
                            <label className="flex cursor-pointer items-center gap-2 font-medium">
                              <input type="checkbox" checked={checkOnly} onChange={(e) => setCheckOnly(e.target.checked)} />
                              Check only
                            </label>
                            <p className={`mt-0.5 ${checkOnly ? "text-zinc-500" : "font-medium text-amber-700 dark:text-amber-400"}`}>
                              {checkOnly
                                ? "Reports whether the server can be upgraded – changes nothing."
                                : "Checks first; if no check fails, upgrades to the next release and reboots."}
                            </p>
                          </div>
                        )}
                      </Fragment>
                    ))}
                  </fieldset>
                ))}
              </div>
              {analyzing && (
                <p className="border-t border-zinc-200 px-3 py-2 text-xs text-zinc-500 dark:border-zinc-700">
                  Log analysis sends collected log lines to the LLM provider configured in Settings.
                </p>
              )}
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
        </div>,
        document.body,
      )}
      <ConfirmDialog
        open={confirming}
        title="Change the server?"
        confirmLabel="Run"
        busy={running}
        message={
          <div className="space-y-2">
            <p>
              The selection contains task{actions.length === 1 ? "" : "s"} that change{" "}
              <strong>{target.type === "server" ? target.server.name : `${servers.length} server${servers.length === 1 ? "" : "s"} of group ${target.group.name}`}</strong>:
            </p>
            <ul className="list-disc pl-5">
              {actions.map((t) => (
                <li key={t.id}>
                  <strong>{t.name}</strong> – {actionDescription(t)}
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
