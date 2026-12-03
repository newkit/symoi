import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../api/client";

export interface AsyncState<T> {
  data: T | undefined;
  error: string | null;
  /** true only while there is no data yet (first load) */
  loading: boolean;
  /** true during any in-flight request, including background refreshes */
  refreshing: boolean;
  reload: () => Promise<void>;
  setData: (d: T) => void;
}

/**
 * Run an async loader when deps change, optionally polling every `refreshMs`.
 * Previous data is kept during polling refreshes; with `keepPrevious` it is also kept
 * when deps change (e.g. switching a chart's time range), so views don't flash.
 */
export function useAsync<T>(fn: () => Promise<T>, deps: unknown[], opts: { refreshMs?: number; enabled?: boolean; keepPrevious?: boolean } = {}): AsyncState<T> {
  const { refreshMs, enabled = true, keepPrevious = false } = opts;
  const [data, setData] = useState<T | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const fnRef = useRef(fn);
  fnRef.current = fn;
  const seq = useRef(0);
  const inFlight = useRef(0);

  const reload = useCallback(async () => {
    const my = ++seq.current;
    inFlight.current++;
    setRefreshing(true);
    try {
      const d = await fnRef.current();
      if (my === seq.current) {
        setData(d);
        setError(null);
      }
    } catch (e) {
      if (my === seq.current) setError(errorMessage(e));
    } finally {
      inFlight.current--;
      if (my === seq.current) setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    if (!enabled) return;
    if (!keepPrevious) {
      setData(undefined);
      setError(null);
    }
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, enabled]);

  useEffect(() => {
    if (!enabled || !refreshMs) return;
    const t = window.setInterval(() => {
      // a slow backend must not pile up requests: skip the tick while one runs
      if (document.visibilityState === "visible" && inFlight.current === 0) void reload();
    }, refreshMs);
    return () => window.clearInterval(t);
  }, [refreshMs, enabled, reload]);

  return { data, error, loading: data === undefined && error === null && enabled, refreshing, reload, setData };
}
