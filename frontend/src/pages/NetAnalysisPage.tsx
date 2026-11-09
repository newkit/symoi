import { useEffect, useMemo, useRef, useState } from "react";
import { Info, Play, Square, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { NetCaptureState, NetEvent, NetLine, NetProbe, NetTool, Server } from "../api/types";
import { ErrorBox, PageHeader, Section, Spinner, Tabs } from "../components/ui";
import { useToast } from "../components/Toast";
import { useAsync } from "../lib/useAsync";
import { useThresholds } from "../lib/settings";
import { appendLines, formatTime, lineClass, nameWidth, padName, type DisplayLine } from "../lib/netstream";
import { seriesColor } from "../lib/status";

/** Per-server editable capture settings (seeded from the stored prefs). */
interface RowEdit {
  filter: string;
  interface: string;
  tool: NetTool;
}

const DEFAULT_EDIT: RowEdit = { filter: "", interface: "", tool: "auto" };

export function NetAnalysisPage() {
  const toast = useToast();
  const serversRes = useAsync(() => api.listServers(), []);
  const servers: Server[] = serversRes.data ?? [];
  const settings = useThresholds();
  const tz = settings.timezone || undefined;

  const [edits, setEdits] = useState<Record<number, RowEdit>>({});
  const [probes, setProbes] = useState<Record<number, { loading: boolean; data?: NetProbe; error?: string }>>({});
  const [running, setRunning] = useState<Record<number, NetCaptureState>>({});
  const [lastStatus, setLastStatus] = useState<Record<number, { state: string; detail: string }>>({});
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [lines, setLines] = useState<DisplayLine[]>([]);
  const [mode, setMode] = useState<"all" | "per">("all");
  const [autoScroll, setAutoScroll] = useState(true);
  const [connected, setConnected] = useState(false);
  const [busy, setBusy] = useState(false);

  // stored per-server settings (filter / interface / tool)
  useEffect(() => {
    api
      .netPrefs()
      .then((rows) =>
        setEdits((prev) => {
          const next = { ...prev };
          for (const p of rows) if (!next[p.server_id]) next[p.server_id] = { filter: p.filter, interface: p.interface, tool: p.tool };
          return next;
        }),
      )
      .catch(() => {});
  }, []);

  const refreshState = async () => {
    try {
      const list = await api.netState();
      setRunning(Object.fromEntries(list.map((c) => [c.server_id, c])));
    } catch {
      // polled in the background – errors surface through the stream status
    }
  };
  useEffect(() => {
    void refreshState();
    const t = setInterval(() => void refreshState(), 10_000);
    return () => clearInterval(t);
  }, []);

  // live stream: buffer incoming lines and flush in batches (no re-render per packet)
  const pending = useRef<NetLine[]>([]);
  useEffect(() => {
    const es = new EventSource("/api/net-analysis/stream");
    es.onopen = () => setConnected(true);
    es.onerror = () => setConnected(false);
    es.onmessage = (m) => {
      let ev: NetEvent;
      try {
        ev = JSON.parse(m.data) as NetEvent;
      } catch {
        return;
      }
      if (ev.type === "line") {
        pending.current.push(ev);
      } else {
        setLastStatus((prev) => ({ ...prev, [ev.server_id]: { state: ev.state, detail: ev.detail } }));
        if (ev.state === "error" || ev.state === "timeout") toast.error(`${ev.server_name}: ${ev.detail}`);
        void refreshState();
      }
    };
    const flush = setInterval(() => {
      if (pending.current.length === 0) return;
      const batch = pending.current;
      pending.current = [];
      setLines((prev) => appendLines(prev, batch));
    }, 200);
    return () => {
      es.close();
      clearInterval(flush);
    };
  }, []);

  // one stable color per server (same palette as the charts)
  const colorOf = useMemo(() => {
    const m = new Map<number, string>();
    servers.forEach((s, i) => m.set(s.id, seriesColor(i)));
    return (id: number) => m.get(id) ?? "var(--series-1)";
  }, [servers]);

  const probe = async (id: number) => {
    setProbes((p) => ({ ...p, [id]: { loading: true } }));
    try {
      const data = await api.netProbe(id);
      setProbes((p) => ({ ...p, [id]: { loading: false, data } }));
      setEdits((prev) => {
        const e = prev[id] ?? DEFAULT_EDIT;
        if (e.interface) return prev;
        const first = data.interfaces.find((i) => i.name !== "lo" && i.name !== "lo0") ?? data.interfaces[0];
        return first ? { ...prev, [id]: { ...e, interface: first.name } } : prev;
      });
    } catch (err) {
      setProbes((p) => ({ ...p, [id]: { loading: false, error: errorMessage(err) } }));
    }
  };

  // ---- setting changes: persist them and refresh a running capture ----

  const runningRef = useRef(running);
  runningRef.current = running;
  const commitTimers = useRef(new Map<number, ReturnType<typeof setTimeout>>());

  /**
   * Persist the settings of a server and – while a capture is running –
   * restart it with the new settings (the backend replaces a running
   * capture). Debounced per server, so typing a filter does not restart
   * the capture for every keystroke.
   */
  const commitEdit = (id: number, edit: RowEdit, delayMs: number) => {
    const timers = commitTimers.current;
    const prev = timers.get(id);
    if (prev) clearTimeout(prev);
    timers.set(
      id,
      setTimeout(async () => {
        timers.delete(id);
        try {
          await api.putNetPrefs(id, edit);
          if (runningRef.current[id]) {
            const r = await api.netStart([{ server_id: id, ...edit }]);
            for (const e of r.errors) toast.error(`${servers.find((s) => s.id === e.server_id)?.name ?? e.server_id}: ${e.error}`);
            await refreshState();
          }
        } catch (e) {
          toast.error(errorMessage(e));
        }
      }, delayMs),
    );
  };

  const applyEdit = (id: number, patch: Partial<RowEdit>, restartDelayMs: number) => {
    const merged = { ...(edits[id] ?? DEFAULT_EDIT), ...patch };
    setEdits((prev) => ({ ...prev, [id]: { ...(prev[id] ?? DEFAULT_EDIT), ...patch } }));
    commitEdit(id, merged, restartDelayMs);
  };

  const startServers = async (ids: number[]) => {
    if (ids.length === 0) return;
    setBusy(true);
    try {
      const r = await api.netStart(ids.map((id) => ({ server_id: id, ...(edits[id] ?? DEFAULT_EDIT) })));
      for (const e of r.errors) toast.error(`${servers.find((s) => s.id === e.server_id)?.name ?? e.server_id}: ${e.error}`);
      if (r.started.length > 0) {
        toast.success(`Capture started on ${r.started.length} server${r.started.length === 1 ? "" : "s"}`);
        for (const s of r.started) setSelected((prev) => new Set(prev).add(s.server_id));
      }
      await refreshState();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const stopServers = async (ids: number[]) => {
    setBusy(true);
    try {
      await api.netStop(ids);
      await refreshState();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const anyRunning = Object.keys(running).length > 0;
  const perServer = useMemo(() => {
    const byId = new Map<number, DisplayLine[]>();
    const names = new Map<number, string>();
    for (const l of lines) {
      names.set(l.serverId, l.serverName);
      let arr = byId.get(l.serverId);
      if (!arr) {
        arr = [];
        byId.set(l.serverId, arr);
      }
      arr.push(l);
    }
    for (const c of Object.values(running)) names.set(c.server_id, c.server_name);
    const ids = [...new Set([...byId.keys(), ...Object.keys(running).map(Number)])].sort((a, b) => a - b);
    return ids.map((id) => ({ id, name: names.get(id) ?? String(id), lines: byId.get(id) ?? [] }));
  }, [lines, running]);

  // every server shown in the output pads its name to the same width,
  // so the columns after it stay aligned (monospace output)
  const pad = useMemo(
    () => nameWidth([...lines.map((l) => l.serverName), ...Object.values(running).map((c) => c.server_name)]),
    [lines, running],
  );

  if (serversRes.loading) return <Spinner />;
  if (serversRes.error) return <ErrorBox error={serversRes.error} onRetry={() => void serversRes.reload()} />;

  return (
    <div className="space-y-5">
      <PageHeader title="Network Analysis" subtitle="Capture packets on your servers with tshark or tcpdump and watch the output live, streamed over SSH." />

      <Section
        title="Servers"
        actions={
          <div className="flex gap-2">
            <button className="btn-primary" disabled={busy || selected.size === 0} onClick={() => void startServers([...selected])} title="Start a capture on every selected server">
              <Play className="size-4" /> Start selected ({selected.size})
            </button>
          </div>
        }
      >
        {servers.length === 0 ? (
          <p className="help">No servers defined yet – add them under Servers.</p>
        ) : (
          <div className="space-y-2">
            {servers.map((s) => {
              const e = edits[s.id] ?? DEFAULT_EDIT;
              const p = probes[s.id];
              const run = running[s.id];
              const last = lastStatus[s.id];
              const toolHint = p?.data ? (p.data.tools.tshark ? "tshark available" : p.data.tools.tcpdump ? "tcpdump available" : "no capture tool found") : undefined;
              return (
                <div key={s.id} className="card p-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <input
                      type="checkbox"
                      className="size-4"
                      checked={selected.has(s.id)}
                      onChange={() =>
                        setSelected((prev) => {
                          const next = new Set(prev);
                          if (next.has(s.id)) next.delete(s.id);
                          else next.add(s.id);
                          return next;
                        })
                      }
                      aria-label={`Select ${s.name}`}
                    />
                    <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: colorOf(s.id) }} />
                    <div className="mr-2 min-w-36">
                      <div className="text-sm font-medium">{s.name}</div>
                      <div className="text-xs text-zinc-500 dark:text-zinc-400">
                        {s.username}@{s.hostname}:{s.port}
                      </div>
                    </div>
                    <select
                      className="input w-auto text-xs"
                      value={e.tool}
                      onChange={(ev) => applyEdit(s.id, { tool: ev.target.value as NetTool }, 0)}
                      title="Capture tool (auto prefers tshark, falls back to tcpdump). Changing it restarts a running capture."
                    >
                      <option value="auto">auto{p?.data ? (p.data.tools.tshark ? " (tshark)" : p.data.tools.tcpdump ? " (tcpdump)" : "") : ""}</option>
                      <option value="tshark">tshark (Wireshark)</option>
                      <option value="tcpdump">tcpdump</option>
                    </select>
                    <select
                      className="input w-auto min-w-40 text-xs"
                      value={e.interface}
                      onChange={(ev) => applyEdit(s.id, { interface: ev.target.value }, 0)}
                      onFocus={() => !p && void probe(s.id)}
                      title="Interface to capture on. Changing it restarts a running capture."
                    >
                      <option value="">{p?.data ? "select interface…" : "load interfaces…"}</option>
                      {(p?.data?.interfaces ?? []).map((i) => (
                        <option key={i.name} value={i.name}>
                          {i.name}
                          {i.addresses.length > 0 ? ` (${i.addresses[0]}${i.addresses.length > 1 ? ` +${i.addresses.length - 1}` : ""})` : ""}
                        </option>
                      ))}
                    </select>
                    <input
                      className="input w-56 font-mono text-xs"
                      placeholder="filter, e.g. not port 22"
                      value={e.filter}
                      onChange={(ev) => applyEdit(s.id, { filter: ev.target.value }, 900)}
                      title="Capture filter (BPF) executed on the server – a running capture restarts shortly after changes"
                    />
                    <div className="ml-auto flex items-center gap-2">
                      {run ? (
                        <span className="inline-flex items-center gap-1.5 text-xs font-medium text-green-700 dark:text-green-400" title={`${run.tool} on ${run.interface}${run.filter ? ` – ${run.filter}` : ""}`}>
                          <span className="size-2 animate-pulse rounded-full bg-green-500" /> capturing · {run.tool}
                        </span>
                      ) : last ? (
                        <span
                          className={`text-xs font-medium ${last.state === "error" ? "text-red-600 dark:text-red-400" : "text-zinc-500 dark:text-zinc-400"}`}
                          title={last.detail}
                        >
                          {last.state}
                        </span>
                      ) : (
                        <span className="text-xs text-zinc-400">idle</span>
                      )}
                      {run ? (
                        <button className="btn-secondary" disabled={busy} onClick={() => void stopServers([s.id])}>
                          <Square className="size-3.5" /> Stop
                        </button>
                      ) : (
                        <button className="btn-secondary" disabled={busy} onClick={() => void startServers([s.id])}>
                          <Play className="size-3.5" /> Start
                        </button>
                      )}
                    </div>
                  </div>
                  {(p?.data || p?.error) && (
                    <div className="mt-2 border-t border-zinc-100 pt-2 text-xs text-zinc-500 dark:border-zinc-800 dark:text-zinc-400">
                      {p?.data && (
                        <>
                          <span className="font-medium">Interfaces:</span>{" "}
                          {p.data.interfaces.length === 0
                            ? "none reported"
                            : p.data.interfaces.map((i) => (
                                <span key={i.name} className="mr-3 inline-block">
                                  <span className="font-mono">{i.name}</span>{" "}
                                  {i.addresses.length > 0 ? <span className="text-zinc-400">{i.addresses.join(", ")}</span> : <span className="text-zinc-400">no address</span>}
                                </span>
                              ))}
                          {toolHint && (
                            <span className={`ml-2 ${p.data.tools.tshark || p.data.tools.tcpdump ? "" : "text-amber-600 dark:text-amber-400"}`}>· {toolHint}</span>
                          )}
                        </>
                      )}
                      {p?.data?.error && <div className="text-amber-600 dark:text-amber-400">{p.data.error}</div>}
                      {p?.error && <div className="text-red-600 dark:text-red-400">{p.error}</div>}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </Section>

      <Section
        title="Live output"
        actions={
          <div className="flex items-center gap-3">
            <Tabs tabs={[{ id: "all", label: "All servers" }, { id: "per", label: "Per server" }]} value={mode} onChange={setMode} />
            <label className="flex items-center gap-1.5 text-xs font-medium text-zinc-600 dark:text-zinc-400" title="Follow the newest lines – scrolling up in the output turns it off, scrolling back to the bottom turns it on again">
              <input type="checkbox" className="size-3.5" checked={autoScroll} onChange={(ev) => setAutoScroll(ev.target.checked)} /> autoscroll
            </label>
            <button className="btn-ghost" onClick={() => setLines([])} disabled={lines.length === 0}>
              <Trash2 className="size-4" /> Clear
            </button>
            <button className="btn-secondary" disabled={!anyRunning || busy} onClick={() => void stopServers([])}>
              <Square className="size-3.5" /> Stop all
            </button>
          </div>
        }
      >
        <div className="mb-2 flex items-center gap-2 text-xs text-zinc-500 dark:text-zinc-400">
          <span className={`size-2 rounded-full ${connected ? "bg-green-500" : "bg-zinc-400 animate-pulse"}`} />
          {connected ? "live" : "connecting…"}
          <span>· {lines.length} line{lines.length === 1 ? "" : "s"}</span>
          <span className="ml-auto inline-flex items-center gap-1" title="Captures auto-stop after 15 minutes">
            <Info className="size-3" /> auto-stop after 15 min
          </span>
        </div>
        {mode === "all" ? (
          <OutputPane lines={lines} colorOf={colorOf} showServer pad={pad} tz={tz} autoScroll={autoScroll} onAutoScrollChange={setAutoScroll} />
        ) : perServer.length === 0 ? (
          <p className="help">No captures yet.</p>
        ) : (
          <div className="space-y-4">
            {perServer.map(({ id, name, lines: serverLines }) => (
              <div key={id}>
                <div className="mb-1 flex flex-wrap items-center gap-2 text-sm font-medium">
                  <span className="size-2.5 rounded-full" style={{ backgroundColor: colorOf(id) }} />
                  {name}
                  {running[id] && (
                    <span className="text-xs font-normal text-zinc-500 dark:text-zinc-400">
                      {running[id].tool} on {running[id].interface}
                      {running[id].filter ? ` · ${running[id].filter}` : ""}
                    </span>
                  )}
                </div>
                <OutputPane lines={serverLines} colorOf={colorOf} tz={tz} autoScroll={autoScroll} onAutoScrollChange={setAutoScroll} />
              </div>
            ))}
          </div>
        )}
        <p className="help">
          The filter is a capture filter (BPF) executed on the server, e.g. <span className="font-mono">port 443</span>,{" "}
          <span className="font-mono">host 10.0.0.1</span> or <span className="font-mono">not port 22</span> (recommended – otherwise the
          SSH stream of the capture itself shows up). Changing the filter, interface or tool of a running capture restarts it
          automatically.
        </p>
      </Section>
    </div>
  );
}

/** Monospace output pane; follows the newest lines while autoscroll is on. */
function OutputPane({
  lines,
  colorOf,
  showServer,
  pad = 0,
  tz,
  autoScroll,
  onAutoScrollChange,
}: {
  lines: DisplayLine[];
  colorOf: (id: number) => string;
  showServer?: boolean;
  /** width the server names are padded to (aligned columns) */
  pad?: number;
  tz?: string;
  autoScroll: boolean;
  onAutoScrollChange: (v: boolean) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const onScroll = () => {
    const el = ref.current;
    if (!el) return;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    // scrolling away from the bottom turns autoscroll off,
    // scrolling back to the bottom turns it on again
    if (!atBottom && autoScroll) onAutoScrollChange(false);
    if (atBottom && !autoScroll) onAutoScrollChange(true);
  };
  useEffect(() => {
    const el = ref.current;
    if (el && autoScroll) el.scrollTop = el.scrollHeight;
  }, [lines, autoScroll]);
  return (
    <div
      ref={ref}
      onScroll={onScroll}
      className="max-h-[28rem] overflow-y-auto rounded-md border border-zinc-200 bg-zinc-50 p-3 font-mono text-xs leading-5 dark:border-zinc-800 dark:bg-zinc-950"
    >
      {lines.length === 0 ? (
        <div className="text-zinc-400">waiting for packets…</div>
      ) : (
        lines.map((l) => (
          <div key={l.key} className="flex gap-2 whitespace-pre-wrap break-all">
            <span className="shrink-0 tabular-nums text-zinc-400">{formatTime(l.ts, tz)}</span>
            {showServer && (
              <span className="shrink-0 whitespace-pre font-semibold" style={{ color: colorOf(l.serverId) }}>
                {padName(l.serverName, pad)}
              </span>
            )}
            <span className={lineClass(l.cls)}>{l.text}</span>
          </div>
        ))
      )}
    </div>
  );
}
