import { AlertTriangle, Loader2, Radar, Sparkles } from "lucide-react";
import type { ProbeResult, Task, TaskKindInfo } from "../api/types";
import { GROUP_ORDER, kindInfo, kindSupported, taskGroup } from "../lib/runSelection";
import { KNOWN_CAPABILITIES, toggleCapability } from "../lib/serverSetup";

/**
 * Server dialog: capabilities (selected manually or probed) and the tasks that
 * will run on the server – preselected from the capabilities and the tasks'
 * targets, adjustable per task.
 */
export function ServerSetupSection({
  caps,
  onCaps,
  canReset,
  probe,
  onProbe,
  tasks,
  kinds,
  selected,
  onToggleTask,
  onReset,
  showCapabilities = true,
}: {
  caps: string[] | null;
  onCaps: (c: string[] | null) => void;
  /** new servers only: back to "detect on first contact" */
  canReset: boolean;
  probe: ProbeResult | "pending" | null;
  onProbe: () => void;
  tasks: Task[] | null;
  kinds: TaskKindInfo[];
  selected: Record<number, boolean>;
  onToggleTask: (id: number) => void;
  onReset: () => void;
  /** false for switches: their capabilities follow from the device type and SNMP */
  showCapabilities?: boolean;
}) {
  const extra = (caps ?? []).filter((c) => !KNOWN_CAPABILITIES.some((k) => k.id === c));
  const count = tasks ? tasks.filter((t) => selected[t.id]).length : 0;
  return (
    <>
      {showCapabilities && <fieldset className="sm:col-span-6">
        <legend className="label">Capabilities</legend>
        <div className="mb-2 flex flex-wrap items-center gap-2">
          <button type="button" className="btn-secondary" onClick={onProbe} disabled={probe === "pending"} title="Connect with the values above and detect what the server runs">
            {probe === "pending" ? <Loader2 className="size-4 animate-spin" /> : <Radar className="size-4" />} Probe capabilities
          </button>
          {canReset && caps !== null && (
            <button type="button" className="text-xs text-blue-600 hover:underline dark:text-blue-400" onClick={() => onCaps(null)} title="Let the first OS information run detect them">
              Reset (detect on first contact)
            </button>
          )}
          {probe && probe !== "pending" && (
            <span className={`text-xs ${probe.success ? "text-emerald-700 dark:text-emerald-400" : "text-red-600 dark:text-red-400"}`}>
              {probe.success ? `Detected: ${probe.message}` : `Probe failed: ${probe.message}`}
            </span>
          )}
        </div>
        {(["System", "Virtualization", "Services"] as const).map((g) => (
          <div key={g} className="mb-1.5 flex flex-wrap items-center gap-1.5">
            <span className="w-24 text-xs font-medium text-zinc-500">{g}</span>
            {KNOWN_CAPABILITIES.filter((k) => k.group === g).map((k) => {
              const on = (caps ?? []).includes(k.id);
              return (
                <label
                  key={k.id}
                  className={`flex cursor-pointer items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs ${on ? "border-blue-500 bg-blue-50 dark:bg-blue-950/40" : "border-zinc-200 dark:border-zinc-700"}`}
                >
                  <input type="checkbox" className="size-3 accent-blue-600" checked={on} onChange={() => onCaps(toggleCapability(caps, k.id))} />
                  {k.label}
                </label>
              );
            })}
          </div>
        ))}
        {extra.length > 0 && <p className="help">Also detected: {extra.join(", ")}</p>}
        <p className="help">
          {caps === null
            ? "Not known yet – the first OS information run detects them. Until then only generic and Linux tasks run."
            : "The OS information task (hourly) updates them with what it detects."}
        </p>
      </fieldset>}

      <fieldset className="sm:col-span-6">
        <legend className="label flex w-full items-center justify-between">
          <span>Tasks on this server {tasks && <span className="font-normal text-zinc-500">({count} of {tasks.length} selected)</span>}</span>
          {tasks && (
            <button type="button" className="text-xs font-normal text-blue-600 hover:underline dark:text-blue-400" onClick={onReset} title="Select from the capabilities and the tasks' targets">
              Suggested selection
            </button>
          )}
        </legend>
        {!tasks ? (
          <div className="flex items-center gap-2 text-sm text-zinc-500">
            <Loader2 className="size-4 animate-spin" /> Loading tasks…
          </div>
        ) : (
          <div className="max-h-64 overflow-auto rounded-md border border-zinc-200 p-2 dark:border-zinc-800">
            {GROUP_ORDER.map((g) => {
              const list = tasks.filter((t) => taskGroup(t, kinds) === g.id).sort((a, b) => a.name.localeCompare(b.name));
              if (list.length === 0) return null;
              return (
                <div key={g.id} className="mb-1">
                  <div className="px-1 py-0.5 text-[11px] font-semibold uppercase tracking-wide text-zinc-400">
                    {g.label} <span className="font-normal normal-case tracking-normal">– {g.hint}</span>
                  </div>
                  <div className="grid sm:grid-cols-2">
                    {list.map((t) => {
                      const info = kindInfo(t, kinds);
                      const supported = kindSupported(info, caps);
                      return (
                        <label key={t.id} className="flex cursor-pointer items-start gap-2 rounded px-1 py-0.5 text-sm hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                          <input type="checkbox" className="mt-0.5 size-4 accent-blue-600" checked={!!selected[t.id]} onChange={() => onToggleTask(t.id)} />
                          <span className={`min-w-0 ${supported ? "" : "text-zinc-400"}`}>
                            <span className="flex items-center gap-1">
                              {info?.changes_server && <AlertTriangle className="size-3.5 shrink-0 text-amber-500" aria-label="changes the server" />}
                              {g.id === "analyze" && <Sparkles className="size-3.5 shrink-0 text-violet-500" aria-label="LLM analysis" />}
                              <span className="truncate">{t.name}</span>
                            </span>
                            {!supported && <span className="block text-[11px]">needs {info?.requires.join(" or ")}{selected[t.id] ? " – skipped until detected" : ""}</span>}
                            {supported && !t.enabled && <span className="block text-[11px] text-zinc-400">task disabled</span>}
                          </span>
                        </label>
                      );
                    })}
                  </div>
                </div>
              );
            })}
          </div>
        )}
        <p className="help">Saving assigns exactly these tasks to the server (the same as its Tasks tab: servers covered by “All servers” or a group are excluded when unchecked). Maintenance tasks only run when started.</p>
      </fieldset>
    </>
  );
}
