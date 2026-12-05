import { useEffect, useRef, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { ArrowLeft, Plug, Unplug } from "lucide-react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api } from "../api/client";
import { useAsync } from "../lib/useAsync";
import { type ConsoleMode, type ServerMessage, consoleWsUrl, endMessage, moshUnavailable, parseServerMessage, resizeMessage } from "../lib/console";
import { ErrorBox, Spinner, Toggle } from "../components/ui";

type State = "idle" | "connecting" | "open" | "closed";

export function ConsolePage() {
  const serverId = Number(useParams().id);
  const info = useAsync(() => api.consoleInfo(serverId), [serverId]);
  const [mode, setMode] = useState<ConsoleMode>("ssh");
  const [root, setRoot] = useState(false);
  const [state, setState] = useState<State>("idle");
  const box = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const ws = useRef<WebSocket | null>(null);

  // one terminal for the page; sessions reuse it
  useEffect(() => {
    if (!box.current || term.current) return;
    const t = new Terminal({ cursorBlink: true, fontSize: 14, fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace", scrollback: 5000 });
    const f = new FitAddon();
    t.loadAddon(f);
    t.open(box.current);
    f.fit();
    t.onData((d) => {
      if (ws.current?.readyState === WebSocket.OPEN) ws.current.send(new TextEncoder().encode(d));
    });
    t.onResize(({ cols, rows }) => {
      if (ws.current?.readyState === WebSocket.OPEN) ws.current.send(resizeMessage(cols, rows));
    });
    const ro = new ResizeObserver(() => f.fit());
    ro.observe(box.current);
    term.current = t;
    fit.current = f;
    return () => {
      ro.disconnect();
      ws.current?.close();
      t.dispose();
      term.current = null;
    };
  }, [info.data]);

  const connect = () => {
    const t = term.current;
    if (!t) return;
    fit.current?.fit();
    t.reset();
    t.write(`\x1b[2mConnecting to ${info.data?.target} via ${mode}${root ? " (root)" : ""}…\x1b[0m\r\n`);
    setState("connecting");
    const sock = new WebSocket(consoleWsUrl(window.location, serverId, { mode, root, cols: t.cols, rows: t.rows }));
    sock.binaryType = "arraybuffer";
    let last: ServerMessage | null = null;
    sock.onopen = () => {
      setState("open");
      t.focus();
    };
    sock.onmessage = (e) => {
      if (typeof e.data === "string") last = parseServerMessage(e.data) ?? last;
      else t.write(new Uint8Array(e.data as ArrayBuffer));
    };
    sock.onclose = (e) => {
      t.write(endMessage(last, e.code));
      setState("closed");
      if (ws.current === sock) ws.current = null;
    };
    ws.current = sock;
  };

  const disconnect = () => ws.current?.close(1000);

  if (!Number.isFinite(serverId)) return <ErrorBox error="Invalid server id" />;
  if (info.loading) return <Spinner />;
  if (!info.data) return <ErrorBox error={info.error ?? "Not found"} onRetry={() => void info.reload()} />;
  const i = info.data;
  const moshBlocked = moshUnavailable(i);
  const busy = state === "connecting" || state === "open";

  return (
    <div className="flex h-[calc(100vh-6rem)] flex-col">
      <Link to={`/servers/${serverId}`} className="mb-3 inline-flex items-center gap-1 text-sm text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200">
        <ArrowLeft className="size-4" /> {i.name}
      </Link>
      <div className="card mb-3 flex flex-wrap items-center gap-4 p-3">
        <div>
          <h1 className="text-lg font-semibold tracking-tight">Console · {i.name}</h1>
          <div className="font-mono text-xs text-zinc-500">{i.target}</div>
        </div>
        <label className="flex items-center gap-2 text-sm">
          Connection
          <select className="input w-auto py-1" value={mode} onChange={(e) => setMode(e.target.value as ConsoleMode)} disabled={busy} aria-label="Connection">
            <option value="ssh">ssh</option>
            <option value="mosh" disabled={!!moshBlocked}>
              mosh{moshBlocked ? " (unavailable)" : ""}
            </option>
          </select>
        </label>
        {!i.switch && <Toggle checked={root} onChange={setRoot} disabled={busy} label="Root shell (sudo -i)" />}
        {busy ? (
          <button className="btn-secondary" onClick={disconnect}>
            <Unplug className="size-4" /> Disconnect
          </button>
        ) : (
          <button className="btn-primary" onClick={connect}>
            <Plug className="size-4" /> {state === "closed" ? "Reconnect" : "Connect"}
          </button>
        )}
        <span className="text-xs text-zinc-500" data-testid="console-state">
          {state === "open" ? "connected" : state === "connecting" ? "connecting…" : state === "closed" ? "disconnected" : ""}
        </span>
        <p className="help w-full">
          Sessions are audited and close after {Math.round(i.idle_timeout_secs / 60)} minutes without input.
          {moshBlocked && mode === "ssh" ? ` mosh: ${moshBlocked}.` : ""}
          {mode === "mosh" ? " mosh needs UDP ports 60000–61000 open towards the server." : ""}
          {root && i.use_become ? " sudo may ask for the password." : ""}
        </p>
      </div>
      <div className="min-h-0 flex-1 overflow-hidden rounded-lg bg-black p-2" data-testid="console-terminal">
        <div ref={box} className="h-full w-full" />
      </div>
    </div>
  );
}
