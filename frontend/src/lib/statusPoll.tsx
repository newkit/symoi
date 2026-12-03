import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api } from "../api/client";
import type { ServerStatus } from "../api/types";
import { useAsync, type AsyncState } from "./useAsync";

/** Background rate of the shared status poll (favicon / sidebar health). */
export const STATUS_POLL_MS = 30_000;

/** Effective poll interval: the fastest one any consumer asks for, at most `base`. */
export function pollInterval(base: number, wanted: number[]): number {
  return Math.min(base, ...wanted.filter((ms) => ms > 0));
}

interface Ctx {
  state: AsyncState<ServerStatus[]>;
  want: (ms: number) => () => void;
}

const StatusCtx = createContext<Ctx | null>(null);

/**
 * One `/api/status` poll for the whole app. The favicon and the Status page
 * used to poll the same endpoint independently (every 30 s and 15 s); now
 * they share the data, and the poll runs at the fastest rate requested.
 */
export function StatusPollProvider({ children }: { children: ReactNode }) {
  const [wanted, setWanted] = useState<number[]>([]);
  const state = useAsync(() => api.status(), [], { refreshMs: pollInterval(STATUS_POLL_MS, wanted), keepPrevious: true });
  const want = useCallback((ms: number) => {
    setWanted((w) => [...w, ms]);
    return () =>
      setWanted((w) => {
        const i = w.indexOf(ms);
        return i < 0 ? w : [...w.slice(0, i), ...w.slice(i + 1)];
      });
  }, []);
  return <StatusCtx.Provider value={{ state, want }}>{children}</StatusCtx.Provider>;
}

/** The shared server status; `refreshMs` asks for a faster poll while mounted. */
export function useServerStatus(refreshMs?: number): AsyncState<ServerStatus[]> {
  const ctx = useContext(StatusCtx);
  if (!ctx) throw new Error("useServerStatus needs a StatusPollProvider");
  const { want } = ctx;
  const { reload } = ctx.state;
  useEffect(() => (refreshMs ? want(refreshMs) : undefined), [refreshMs, want]);
  // a page asking for a faster poll shows fresh data at once, not the last background snapshot
  useEffect(() => {
    if (refreshMs) void reload();
  }, [refreshMs, reload]);
  return ctx.state;
}
