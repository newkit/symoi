import { useMemo, useState } from "react";
import { CircleAlert, CircleCheck, CircleX, Search } from "lucide-react";
import { api } from "../../api/client";
import type { AutoremoveData, CleanupData, OsInfoData, RebootData, ReleaseUpgradeData, ResultPoint, UpdatesData, UpgradeData } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { formatBytes, formatDateTime, formatDuration, relativeTime } from "../../lib/format";
import { useSort } from "../../lib/sort";
import { SortTh } from "../../components/SortTh";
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

export function OsTab(props: TabProps) {
  const { detail } = props;
  const p = detail.latest.os_info as ResultPoint<OsInfoData> | undefined;
  if (!p)
    return (
      <div className="space-y-4">
        <Section>
          <EmptyState title="No OS information collected yet" />
        </Section>
        <LastReleaseUpgrade {...props} />
      </div>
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
    ["Detected capabilities", d.capabilities?.length ? d.capabilities.join(", ") : "–"],
  ];
  const reboot = detail.latest.reboot as ResultPoint<RebootData> | undefined;
  if (reboot) {
    const r = reboot.data;
    rows.push([
      "Last reboot task",
      `${relativeTime(reboot.collected_at)} – ${r.rebooted ? `rebooted${r.elapsed_seconds != null ? ` (back after ${formatDuration(r.elapsed_seconds)})` : ""}` : r.reboot_required ? "reboot required, not rebooted" : "not required, skipped"}`,
    ]);
  }
  return (
    <div className="space-y-4">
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
      <LastReleaseUpgrade {...props} />
    </div>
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
      .filter((p) => (!arch || p.arch === arch) && (!needle || p.name.toLowerCase().includes(needle) || p.version.toLowerCase().includes(needle)));
  }, [pkgs, q, arch]);
  const [sorted, sort] = useSort(filtered, { name: (p) => p.name, version: (p) => p.version, arch: (p) => p.arch }, { key: "name", dir: "asc" });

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
              <SortTh sort={sort} k="name">Name</SortTh>
              <SortTh sort={sort} k="version">Version</SortTh>
              <SortTh sort={sort} k="arch">Arch</SortTh>
            </tr>
          </thead>
          <tbody>
            {sorted.slice(0, shown).map((p, i) => (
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

const CHECK_ICON = {
  ok: <CircleCheck className="size-4 shrink-0 text-emerald-600" aria-label="ok" />,
  warning: <CircleAlert className="size-4 shrink-0 text-amber-500" aria-label="warning" />,
  error: <CircleX className="size-4 shrink-0 text-red-600" aria-label="error" />,
};

/** Check report / outcome of the last "Upgrade to next release" run. */
function LastReleaseUpgrade({ detail }: TabProps) {
  const r = detail.latest.release_upgrade as ResultPoint<ReleaseUpgradeData> | undefined;
  const [showUnchanged, setShowUnchanged] = useState(false);
  if (!r) return null;
  const d = r.data;
  const target = d.to?.name ?? "the next release";
  const from = `${d.distribution} ${d.from.version}${d.from.codename ? ` (${d.from.codename})` : ""}`;
  const outcome = d.upgraded
    ? { cls: "text-emerald-700 dark:text-emerald-400", text: `Upgraded to ${target}${d.rebooted ? " and rebooted" : ""}` }
    : d.error
      ? { cls: "text-red-700 dark:text-red-400", text: `Upgrade failed during ${d.phase}: ${d.error}` }
      : !d.ready
        ? { cls: "text-red-700 dark:text-red-400", text: d.check_only ? "Not ready – the upgrade would stop at the checks below" : "Stopped at the checks – nothing was changed" }
        : { cls: "text-emerald-700 dark:text-emerald-400", text: "Ready – no check reported an error" };
  const affected = d.repos.filter((x) => x.affected);
  const unchanged = d.repos.filter((x) => !x.affected);
  const repos = showUnchanged ? [...affected, ...unchanged] : affected;
  return (
    <Section title={`Release upgrade${d.check_only ? " check" : ""} · ${relativeTime(r.collected_at)}`}>
      <div className="space-y-3 text-sm">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1" title={formatDateTime(r.collected_at)}>
          <span>
            <strong>{from}</strong> → <strong>{target}</strong>
          </span>
          <span className={`font-medium ${outcome.cls}`}>{outcome.text}</span>
        </div>
        <ul className="space-y-1">
          {d.checks.map((c) => (
            <li key={c.name} className="flex items-start gap-2">
              {CHECK_ICON[c.status] ?? CHECK_ICON.warning}
              <span className="w-32 shrink-0 text-zinc-500">{c.name}</span>
              <span className={c.status === "error" ? "text-red-700 dark:text-red-400" : ""}>{c.message}</span>
            </li>
          ))}
        </ul>
        {d.repos.length > 0 && (
          <div>
            <table className="table-base">
              <thead>
                <tr>
                  <th className="w-8" />
                  <th>Repository</th>
                  <th>Suite</th>
                  <th>Result</th>
                </tr>
              </thead>
              <tbody>
                {repos.map((x) => (
                  <tr key={`${x.name} ${x.uri} ${x.suite}`}>
                    <td>{!x.affected ? <span className="text-zinc-400">–</span> : x.available ? CHECK_ICON.ok : CHECK_ICON.error}</td>
                    <td>
                      <div className="font-medium">
                        {x.name}
                        {x.official && <span className="ml-1.5 text-xs font-normal text-zinc-400">official</span>}
                      </div>
                      {x.uri && <div className="font-mono text-xs break-all text-zinc-500">{x.uri}</div>}
                    </td>
                    <td className="font-mono text-xs whitespace-nowrap">{x.affected ? `${x.suite} → ${x.new_suite}` : x.suite}</td>
                    <td className="text-xs">
                      {!x.affected ? (
                        <span className="text-zinc-500">unchanged</span>
                      ) : x.available ? (
                        "available"
                      ) : (
                        <span className="text-red-700 dark:text-red-400">not available{x.error ? `: ${x.error}` : ""}</span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {unchanged.length > 0 && (
              <button type="button" className="btn-ghost mt-2 text-xs" onClick={() => setShowUnchanged((v) => !v)}>
                {showUnchanged ? "Hide unchanged repositories" : `Show ${unchanged.length} unchanged repositor${unchanged.length === 1 ? "y" : "ies"}`}
              </button>
            )}
          </div>
        )}
      </div>
    </Section>
  );
}

/** Result of the last "Update server" run. */
function LastUpgrade({ detail }: TabProps) {
  const u = detail.latest.upgrade as ResultPoint<UpgradeData> | undefined;
  const [showAll, setShowAll] = useState(false);
  if (!u) return null;
  const d = u.data;
  const rebootedSince = !!detail.latest.os_info && (detail.latest.os_info.data as OsInfoData).boot_id && (detail.latest.os_info.data as OsInfoData).boot_id !== d.boot_id;
  const shown = showAll ? d.upgraded : d.upgraded.slice(0, 10);
  return (
    <Section title={`Last server update · ${relativeTime(u.collected_at)}`}>
      <div className="flex flex-wrap gap-x-6 gap-y-1 text-sm">
        <span>
          <strong>{d.upgraded.length}</strong> package{d.upgraded.length === 1 ? "" : "s"} upgraded
        </span>
        {d.removed.length > 0 && (
          <span>
            <strong>{d.removed.length}</strong> removed
          </span>
        )}
        <span>
          <strong>{d.remaining}</strong> still outstanding
        </span>
        <span title={formatDateTime(u.collected_at)}>{d.pkg_mgr}</span>
        {d.rebooted && <span className="text-emerald-700 dark:text-emerald-400">rebooted</span>}
        {d.reboot_required && !rebootedSince && <span className="font-medium text-amber-600 dark:text-amber-400">reboot required</span>}
        {d.reboot_required && rebootedSince && <span className="text-emerald-700 dark:text-emerald-400">rebooted since</span>}
      </div>
      {d.upgraded.length > 0 && (
        <div className="mt-3">
          <table className="table-base">
            <thead>
              <tr>
                <th>Package</th>
                <th>Version</th>
                <th>Repository</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((x) => (
                <tr key={x.name}>
                  <td className="font-mono text-xs">{x.name}</td>
                  <td className="font-mono text-xs">{x.version}</td>
                  <td className="text-xs text-zinc-500">{x.repo}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {d.upgraded.length > 10 && (
            <button type="button" className="btn-ghost mt-2 text-xs" onClick={() => setShowAll((s) => !s)}>
              {showAll ? "Show fewer" : `Show all ${d.upgraded.length}`}
            </button>
          )}
        </div>
      )}
    </Section>
  );
}

/** Result of the last "Remove unneeded packages" run. */
function LastAutoremove({ detail }: TabProps) {
  const a = detail.latest.autoremove as ResultPoint<AutoremoveData> | undefined;
  if (!a) return null;
  const d = a.data;
  return (
    <Section title={`Last removal of unneeded packages · ${relativeTime(a.collected_at)}`}>
      <div className="text-sm" title={formatDateTime(a.collected_at)}>
        <strong>{d.removed.length}</strong> package{d.removed.length === 1 ? "" : "s"} removed · <strong>{d.remaining}</strong> still unneeded · {d.pkg_mgr}
      </div>
      {d.removed.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-1">
          {d.removed.map((n) => (
            <span key={n} className="rounded bg-zinc-100 px-1.5 py-0.5 font-mono text-xs dark:bg-zinc-800">
              {n}
            </span>
          ))}
        </div>
      )}
    </Section>
  );
}

/** Result of the last "Clear cache and temp files" run. */
function LastCleanup({ detail }: TabProps) {
  const c = detail.latest.cleanup as ResultPoint<CleanupData> | undefined;
  if (!c) return null;
  const d = c.data;
  return (
    <Section title={`Last cache and temp file cleanup${d.dry_run ? " (dry run)" : ""} · ${relativeTime(c.collected_at)}`}>
      <div className="text-sm" title={formatDateTime(c.collected_at)}>
        <strong>{formatBytes(d.freed_bytes)}</strong> {d.dry_run ? "could be freed" : "freed"}
      </div>
      {d.steps.length > 0 && (
        <table className="table-base mt-2">
          <tbody>
            {d.steps.map((s) => (
              <tr key={s.name}>
                <td className="w-40 font-medium">{s.name}</td>
                <td className="tabular w-28 text-right">{formatBytes(s.freed_bytes)}</td>
                <td className="text-xs text-zinc-500">{s.detail}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Section>
  );
}

export function UpdatesTab(props: TabProps) {
  const { detail } = props;
  const p = detail.latest.updates as ResultPoint<UpdatesData> | undefined;
  const [q, setQ] = useState("");
  const list = useMemo(() => {
    const n = q.trim().toLowerCase();
    return (p?.data.upgradable ?? []).filter((u) => !n || u.name.toLowerCase().includes(n) || u.repo.toLowerCase().includes(n));
  }, [p, q]);
  const [sortedList, sort] = useSort(list, { name: (u) => u.name, version: (u) => u.version, repo: (u) => u.repo }, { key: "name", dir: "asc" });
  if (!p)
    return (
      <div className="space-y-4">
        <Section>
          <EmptyState title="No update information collected yet" />
        </Section>
        <LastUpgrade {...props} />
        <LastAutoremove {...props} />
        <LastCleanup {...props} />
      </div>
    );
  const d = p.data;
  return (
    <div className="space-y-4">
      <LastUpgrade {...props} />
      <LastAutoremove {...props} />
      <LastCleanup {...props} />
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
                    <SortTh sort={sort} k="name">Package</SortTh>
                    <SortTh sort={sort} k="version">New version</SortTh>
                    <SortTh sort={sort} k="repo">Repository</SortTh>
                  </tr>
                </thead>
                <tbody>
                  {sortedList.map((u, i) => (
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
