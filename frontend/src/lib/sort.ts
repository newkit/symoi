import { useMemo, useState } from "react";

export type SortValue = string | number | boolean | null | undefined;
export type SortDir = "asc" | "desc";
export interface SortState<K extends string> {
  key: K;
  dir: SortDir;
}

/**
 * Compare two cell values: numbers numerically, strings naturally ("sda2" <
 * "sda10"), booleans false < true. Missing values (null/undefined/NaN) always
 * sort last, whatever the direction.
 */
export function compareValues(a: SortValue, b: SortValue, dir: SortDir): number {
  const missing = (v: SortValue) => v === null || v === undefined || (typeof v === "number" && Number.isNaN(v));
  if (missing(a) || missing(b)) return missing(a) === missing(b) ? 0 : missing(a) ? 1 : -1;
  let c: number;
  if (typeof a === "string" && typeof b === "string") c = a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
  else c = Number(a) - Number(b);
  return dir === "asc" ? c : -c;
}

/** Stable sort of `rows` by the column `state.key`, ties keep their order. */
export function sortRows<T, K extends string>(rows: readonly T[], columns: Record<K, (row: T) => SortValue>, state: SortState<K>): T[] {
  const get = columns[state.key];
  if (!get) return [...rows];
  return rows
    .map((row, i) => ({ row, i, v: get(row) }))
    .sort((x, y) => compareValues(x.v, y.v, state.dir) || x.i - y.i)
    .map((x) => x.row);
}

/** Clicking the sorted column flips the direction; another column starts with its default direction. */
export function nextSort<K extends string>(cur: SortState<K>, key: K, defaultDir: SortDir = "asc"): SortState<K> {
  return cur.key === key ? { key, dir: cur.dir === "asc" ? "desc" : "asc" } : { key, dir: defaultDir };
}

export interface Sorter<K extends string> {
  state: SortState<K>;
  /** Sort by `key`; numeric columns usually start descending (largest first). */
  toggle: (key: K, defaultDir?: SortDir) => void;
}

/** Client side table sorting; returns the sorted rows and the sorter for <SortTh>. */
export function useSort<T, K extends string>(rows: readonly T[], columns: Record<K, (row: T) => SortValue>, initial: SortState<NoInfer<K>>): [T[], Sorter<K>] {
  const [state, setState] = useState<SortState<K>>(initial);
  // columns is usually an inline object: sort again only when rows or order change
  const sorted = useMemo(() => sortRows(rows, columns, state), [rows, state]);
  return [sorted, { state, toggle: (key, defaultDir) => setState((s) => nextSort(s, key, defaultDir)) }];
}
