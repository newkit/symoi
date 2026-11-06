import { useMemo, useState } from "react";
import { Search } from "lucide-react";
import { api } from "../../api/client";
import type { OsInfoData, ResultPoint, UpdatesData } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { formatDateTime, formatDuration, relativeTime } from "../../lib/format";
import { EmptyState, ErrorBox, Section, Spinner } from "../../components/ui";
import type { TabProps } from "./ServerDetailPage";

function SearchInput({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  return (
    <div className="relative">
      <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-zinc-400" />
      <input className="input pl-8" value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} type="search" />
    </div>
  );
}

export function OsTab({ detail }: TabProps) {
  const p = detail.latest.os_info as ResultPoint<OsInfoData> | undefined;
  if (!p)
    return (
      <Section>
        <EmptyState title="No OS information collected yet" />
      </Section>
    );
  const d = p.data;
  const rows: [string, string][] = [
    ["Distribution", `${d.distribution} ${d.version}`],
    ["Major version", d.major_version],
    ["Release / codename", d.release || "–"],
    ["OS family", d.os_family],
    ["Kernel", d.kernel],
    ["Architecture", d.architecture],
    ["Hostname", d.hostname],
    ["Uptime", formatDuration(d.uptime_seconds)],
    ["Package manager", d.pkg_mgr],
  ];
  return (
    <Section title={`Operating system · collected ${relativeTime(p.collected_at)}`}>
      <dl className="grid gap-x-8 gap-y-3 sm:grid-cols-2 lg:grid-cols-3">
        {rows.map(([k, v]) => (
          <div key={k}>
            <dt className="text-xs font-medium uppercase tracking-wide text-zinc-400">{k}</dt>
            <dd className="mt-0.5 break-words text-sm font-medium">{v}</dd>
          </div>
        ))}
      </dl>
    </Section>
  );
}

const PAGE = 200;

export function PackagesTab({ serverId, detail }: TabProps) {
  const res = useAsync(() => api.packages(serverId), [serverId, detail.latest.packages?.id]);
  const [q, setQ] = useState("");
  const [arch, setArch] = useState("");
  const [shown, setShown] = useState(PAGE);
  const pkgs = res.data?.data.packages;
  const arches = useMemo(() => Array.from(new Set((pkgs ?? []).map((p) => p.arch))).sort(), [pkgs]);
  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return (pkgs ?? [])
      .filter((p) => (!arch || p.arch === arch) && (!needle || p.name.toLowerCase().includes(needle) || p.version.toLowerCase().includes(needle)))
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [pkgs, q, arch]);

  if (res.loading) return <Spinner />;
  if (res.error) return <ErrorBox error={res.error} onRetry={() => void res.reload()} />;
  if (!res.data)
    return (
      <Section>
        <EmptyState title="No package list collected yet" />
      </Section>
    );
  return (
    <Section title={`${res.data.data.count} installed packages · collected ${formatDateTime(res.data.collected_at)}`}>
      <div className="mb-3 flex flex-wrap gap-2">
        <div className="min-w-56 flex-1">
          <SearchInput
            value={q}
            onChange={(v) => {
              setQ(v);
              setShown(PAGE);
            }}
            placeholder="Search name or version…"
          />
        </div>
        {arches.length > 1 && (
          <select className="input w-auto" value={arch} onChange={(e) => setArch(e.target.value)} aria-label="Architecture">
            <option value="">All architectures</option>
            {arches.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </select>
        )}
      </div>
      <div className="mb-2 text-xs text-zinc-500">{filtered.length} matching</div>
      <div className="overflow-x-auto">
        <table className="table-base">
          <thead>
            <tr>
              <th>Name</th>
              <th>Version</th>
              <th>Arch</th>
            </tr>
          </thead>
          <tbody>
            {filtered.slice(0, shown).map((p, i) => (
              <tr key={`${p.name}-${p.arch}-${i}`}>
                <td className="font-medium">{p.name}</td>
                <td className="tabular break-all text-zinc-600 dark:text-zinc-300">{p.version}</td>
                <td className="text-zinc-500">{p.arch}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {filtered.length > shown && (
        <div className="mt-3 text-center">
          <button className="btn-secondary" onClick={() => setShown((s) => s + PAGE * 5)}>
            Show more ({filtered.length - shown} remaining)
          </button>
        </div>
      )}
    </Section>
  );
}

export function UpdatesTab({ detail }: TabProps) {
  const p = detail.latest.updates as ResultPoint<UpdatesData> | undefined;
  const [q, setQ] = useState("");
  const list = useMemo(() => {
    const n = q.trim().toLowerCase();
    return (p?.data.upgradable ?? []).filter((u) => !n || u.name.toLowerCase().includes(n) || u.repo.toLowerCase().includes(n)).sort((a, b) => a.name.localeCompare(b.name));
  }, [p, q]);
  if (!p)
    return (
      <Section>
        <EmptyState title="No update information collected yet" />
      </Section>
    );
  const d = p.data;
  return (
    <div className="space-y-4">
      <Section title={`Upgradable packages (${d.upgradable.length}) · ${d.pkg_mgr} · checked ${relativeTime(p.collected_at)}`}>
        {d.upgradable.length === 0 ? (
          <EmptyState title="System is up to date" />
        ) : (
          <>
            <div className="mb-3 max-w-sm">
              <SearchInput value={q} onChange={setQ} placeholder="Filter by name or repository…" />
            </div>
            <div className="max-h-[32rem] overflow-auto">
              <table className="table-base">
                <thead>
                  <tr>
                    <th>Package</th>
                    <th>New version</th>
                    <th>Repository</th>
                  </tr>
                </thead>
                <tbody>
                  {list.map((u, i) => (
                    <tr key={`${u.name}-${i}`}>
                      <td className="font-medium">{u.name}</td>
                      <td className="tabular break-all text-zinc-600 dark:text-zinc-300">{u.version}</td>
                      <td className="text-zinc-500">{u.repo || "–"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
      </Section>
      <Section title={`Removable packages (${d.removable.length})`}>
        {d.removable.length === 0 ? (
          <div className="text-sm text-zinc-500">No orphaned / auto-removable packages.</div>
        ) : (
          <ul className="flex flex-wrap gap-1.5">
            {[...d.removable].sort().map((r) => (
              <li key={r} className="rounded bg-zinc-100 px-2 py-0.5 font-mono text-xs dark:bg-zinc-800">
                {r}
              </li>
            ))}
          </ul>
        )}
      </Section>
    </div>
  );
}
