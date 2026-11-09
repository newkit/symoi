import type { ReactNode } from "react";
import { ArrowDown, ArrowUp, ArrowUpDown } from "lucide-react";
import type { SortDir, Sorter } from "../lib/sort";

/**
 * Sortable table header cell. `numeric` columns are right aligned and sort
 * largest first on the first click.
 */
export function SortTh<K extends string>({
  sort,
  k,
  children,
  numeric = false,
  defaultDir,
  className = "",
}: {
  sort: Sorter<K>;
  k: NoInfer<K>;
  children: ReactNode;
  numeric?: boolean;
  defaultDir?: SortDir;
  className?: string;
}) {
  const active = sort.state.key === k;
  const Icon = !active ? ArrowUpDown : sort.state.dir === "asc" ? ArrowUp : ArrowDown;
  return (
    <th className={`${numeric ? "text-right" : ""} ${className}`} aria-sort={active ? (sort.state.dir === "asc" ? "ascending" : "descending") : "none"}>
      <button
        type="button"
        className={`group inline-flex items-center gap-1 uppercase hover:text-zinc-900 dark:hover:text-zinc-100 ${numeric ? "flex-row-reverse" : ""} ${active ? "text-zinc-800 dark:text-zinc-100" : ""}`}
        onClick={() => sort.toggle(k, defaultDir ?? (numeric ? "desc" : "asc"))}
        title="Sort"
      >
        {children}
        <Icon className={`size-3 shrink-0 ${active ? "" : "opacity-0 group-hover:opacity-60"}`} aria-hidden />
      </button>
    </th>
  );
}
