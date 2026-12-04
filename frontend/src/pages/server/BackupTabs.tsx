import { useState, type ReactNode } from "react";
import type { BackupCoverageData, CoverageGuest, CoverageState, PbsData, PbsDatastore, PbsGroup, ResultPoint, Settings } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { formatBytes, formatDateTime, formatPercent, relativeTime } from "../../lib/format";
import { useSort } from "../../lib/sort";
import type { TabProps } from "./ServerDetailPage";

const good = "text-emerald-700 dark:text-emerald-400";
const bad = "font-medium text-red-600 dark:text-red-400";
const warnCls = "font-medium text-amber-600 dark:text-amber-400";
const muted = "text-zinc-400";

const iso = (ts: number) => new Date(ts * 1000).toISOString();
function When({ ts, cls = "" }: { ts: number | null; cls?: string }) {
  if (ts == null) return <span className={muted}>never</span>;
  return (
    <span className={cls} title={formatDateTime(iso(ts))}>
      {relativeTime(iso(ts))}
    </span>
  );
}
const pct = (d: PbsDatastore) => (d.used_bytes != null && d.total_bytes ? (d.used_bytes * 100) / d.total_bytes : null);
const groupName = (g: { store: string; ns: string; kind: string; id: string }) => `${g.store}${g.ns ? `/${g.ns}` : ""}/${g.kind}/${g.id}`;

/** Overview tile of a Backup Server: fullest datastore and number of problems. */
export function pbsTile(d: PbsData): { value: string; sub: string } {
  if (!d.available) return { value: "–", sub: "not installed" };
  const fullest = d.datastores.reduce<number | null>((m, s) => Math.max(m ?? 0, pct(s) ?? 0), null);
  const stale = d.groups.filter((g) => g.stale && !g.ignored).length;
  const failed = d.groups.filter((g) => g.verify_state === "failed").length;
  const parts = [`${d.groups.length} groups`];
  if (stale) parts.push(`${stale} outdated`);
  if (failed) parts.push(`${failed} failed verify`);
  return { value: fullest == null ? `${d.datastores.length} stores` : formatPercent(fullest), sub: `fullest datastore · ${parts.join(" · ")}` };
}

// ---------------- Proxmox Backup Server ----------------
export function PbsTab({ detail, t }: TabProps) {
  const p = detail.latest.pbs as ResultPoint<PbsData> | undefined;
  if (!p)
    return (
      <Section>
        <EmptyState title="No Proxmox Backup Server data collected yet">Make sure the “Proxmox Backup Server” task targets this server, then run it.</EmptyState>
      </Section>
    );
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="Proxmox Backup Server (proxmox-backup-debug) is not installed on this server" />
      </Section>
    );
  const verifyJobs = d.jobs.filter((j) => j.kind === "verify" && !j.disabled).length;
  return (
    <div className="space-y-4">
      <Section title={`Proxmox Backup Server · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        <dl className="grid gap-x-8 gap-y-3 sm:grid-cols-2 lg:grid-cols-4">
          {(
            [
              ["Version", d.version ?? "–"],
              ["Host", d.hostname || "–"],
              ["Subscription", d.subscription === "active" ? <span className={good}>active</span> : (d.subscription ?? "–")],
              ["Backup groups", `${d.groups.length} (${d.groups.reduce((n, g) => n + g.count, 0)} snapshots)`],
              ["Verify jobs", verifyJobs ? String(verifyJobs) : <span className={d.check_verify ? warnCls : ""}>none</span>],
              ["Outdated after", `${d.stale_backup_hours} h`],
              ["Fingerprint", <span className="font-mono text-xs break-all" title="matches the fingerprint of the PVE storage">{d.fingerprint ?? "–"}</span>],
            ] as [string, ReactNode][]
          ).map(([k, v]) => (
            <div key={k}>
              <dt className="text-xs font-medium uppercase tracking-wide text-zinc-400">{k}</dt>
              <dd className="mt-0.5 text-sm font-medium break-words">{v}</dd>
            </div>
          ))}
        </dl>
      </Section>
      <Section title={`Datastores (${d.datastores.length})`}>
        {d.datastores.length === 0 ? <EmptyState title="No datastores" /> : <DatastoreTable stores={d.datastores} t={t} checkVerify={d.check_verify} />}
      </Section>
      {d.jobs.length > 0 && (
        <Section title={`Jobs (${d.jobs.length})`}>
          <div className="overflow-x-auto">
            <table className="table-base tabular">
              <thead>
                <tr>
                  <th>Type</th>
                  <th>Job</th>
                  <th>Datastore</th>
                  <th>Schedule</th>
                  <th>Last run</th>
                  <th>State</th>
                  <th>Next run</th>
                </tr>
              </thead>
              <tbody>
                {d.jobs.map((j) => (
                  <tr key={`${j.kind}-${j.id}`} className={j.disabled ? muted : ""}>
                    <td className="text-xs">{j.kind}</td>
                    <td className="font-medium" title={j.comment ?? undefined}>{j.id}</td>
                    <td>{j.store}</td>
                    <td className="text-xs">{j.schedule ?? "–"}{j.disabled && " (disabled)"}</td>
                    <td><When ts={j.last_run_end} /></td>
                    <td className={j.last_run_state == null ? muted : j.last_run_state === "OK" ? good : j.disabled ? "" : bad}>{j.last_run_state ?? "–"}</td>
                    <td>{j.next_run ? <When ts={j.next_run} /> : "–"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Section>
      )}
      <Section title={`Backup groups (${d.groups.length})`}>
        {d.groups.length === 0 ? <EmptyState title="No backups" /> : <GroupTable groups={d.groups} />}
      </Section>
      <Section title="Failed backup tasks (last 24 hours)">
        {d.failed_tasks.length === 0 ? (
          <p className="text-sm text-zinc-500">None.</p>
        ) : (
          <table className="table-base tabular">
            <thead>
              <tr>
                <th>Started</th>
                <th>Task</th>
                <th>Object</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {d.failed_tasks.map((x) => (
                <tr key={x.upid || `${x.worker_type}-${x.starttime}`}>
                  <td>{x.starttime ? formatDateTime(iso(x.starttime)) : "–"}</td>
                  <td>{x.worker_type}</td>
                  <td className="text-xs">{x.worker_id ?? "–"}</td>
                  <td className={x.status.startsWith("WARNINGS") ? warnCls : bad}>{x.status}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>
    </div>
  );
}

function DatastoreTable({ stores, t, checkVerify }: { stores: PbsDatastore[]; t: Settings; checkVerify: boolean }) {
  const now = Date.now() / 1000;
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <th>Datastore</th>
            <th className="w-56">Usage</th>
            <th className="text-right">Free</th>
            <th>Estimated full</th>
            <th>Garbage collection</th>
            <th>Verification</th>
          </tr>
        </thead>
        <tbody>
          {stores.map((s) => (
            <tr key={s.name}>
              <td>
                <div className="font-medium">{s.name}</div>
                <div className="text-xs text-zinc-500">{s.path}</div>
                {s.maintenance && <div className={`text-xs ${warnCls}`}>maintenance: {s.maintenance}</div>}
                {s.error && <div className={`text-xs ${bad}`}>{s.error}</div>}
              </td>
              <td>
                <div title={`${formatBytes(s.used_bytes)} of ${formatBytes(s.total_bytes)}`}>
                  <UsageBar percent={pct(s)} warn={t.disk_warn} crit={t.disk_crit} />
                </div>
              </td>
              <td className="text-right">{formatBytes(s.avail_bytes)}</td>
              <td className={s.full_soon ? warnCls : ""}>
                {s.estimated_full == null ? (
                  <span className={muted}>no estimate</span>
                ) : (
                  <span title={formatDateTime(iso(s.estimated_full))}>
                    {s.estimated_full <= now ? "already reached" : formatDateTime(iso(s.estimated_full)).split(/[ ,]/)[0]}
                  </span>
                )}
              </td>
              <td>
                <div className={s.gc_state && s.gc_state !== "OK" ? bad : s.gc_too_old ? warnCls : ""}>
                  {s.gc_state ?? "never ran"} · <When ts={s.gc_last_run} />
                </div>
                <div className="text-xs text-zinc-500">
                  {s.gc_schedule ? `schedule ${s.gc_schedule}` : "no schedule"}
                  {s.gc_pending_bytes ? ` · ${formatBytes(s.gc_pending_bytes)} pending` : ""}
                </div>
              </td>
              <td>
                {s.verify_failed > 0 ? (
                  <span className={bad}>{s.verify_failed} failed</span>
                ) : s.has_verify_job || s.verify_new ? (
                  <span className={good}>{s.has_verify_job ? "verify job" : "verify-new"}</span>
                ) : (
                  <span className={checkVerify && s.snapshots > 0 ? warnCls : muted}>no verify job</span>
                )}
                <div className="text-xs text-zinc-500">
                  {s.snapshots} snapshots{s.unverified ? `, ${s.unverified} never verified` : ""}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function GroupTable({ groups }: { groups: PbsGroup[] }) {
  const [problemsOnly, setProblemsOnly] = useState(false);
  const shown = problemsOnly ? groups.filter((g) => (g.stale && !g.ignored) || g.verify_state === "failed") : groups;
  const [rows, sort] = useSort(
    shown,
    {
      group: (g) => groupName(g), comment: (g) => g.comment ?? "", last: (g) => g.last_backup, count: (g) => g.count,
      size: (g) => g.size_bytes, verify: (g) => g.verify_state ?? "",
    },
    { key: "last", dir: "asc" },
  );
  return (
    <div className="space-y-2">
      <label className="flex items-center gap-2 text-xs text-zinc-500">
        <input type="checkbox" checked={problemsOnly} onChange={(e) => setProblemsOnly(e.target.checked)} />
        only outdated or failed
      </label>
      <div className="overflow-x-auto">
        <table className="table-base tabular">
          <thead>
            <tr>
              <SortTh sort={sort} k="group">Group</SortTh>
              <SortTh sort={sort} k="comment">Comment</SortTh>
              <SortTh sort={sort} k="last">Newest backup</SortTh>
              <SortTh sort={sort} k="count" numeric>Snapshots</SortTh>
              <SortTh sort={sort} k="size" numeric defaultDir="desc">Size</SortTh>
              <SortTh sort={sort} k="verify">Verified</SortTh>
            </tr>
          </thead>
          <tbody>
            {rows.map((g) => (
              <tr key={groupName(g)}>
                <td className="font-medium">{groupName(g)}</td>
                <td>{g.comment || <span className={muted}>–</span>}</td>
                <td>
                  <When ts={g.last_backup} cls={g.stale ? (g.ignored ? muted : warnCls) : ""} />
                  {g.ignored && <span className="ml-1 text-xs text-zinc-400">(ignored)</span>}
                </td>
                <td className="text-right">{g.count}</td>
                <td className="text-right">{formatBytes(g.size_bytes)}</td>
                <td className={g.verify_state === "failed" ? bad : g.verify_state === "ok" ? good : muted}>
                  {g.verify_state ?? "never"}
                  {g.verify_failed > 0 && g.verify_state !== "failed" ? ` (${g.verify_failed} older failed)` : ""}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

// ---------------- Backup coverage (shown in the Proxmox VE tab) ----------------
const STATE_LABEL: Record<CoverageState, [string, string]> = {
  ok: ["backed up", good],
  missing: ["no backup", bad],
  stale: ["outdated", warnCls],
  name_mismatch: ["other guest?", warnCls],
  not_in_job: ["no backup job", warnCls],
  unmonitored: ["PBS not monitored", muted],
  other_storage: ["not on a PBS", muted],
  ignored: ["ignored", muted],
};

export function CoverageSection({ detail }: { detail: TabProps["detail"] }) {
  const p = detail.latest.backup_coverage as ResultPoint<BackupCoverageData> | undefined;
  const [allNodes, setAllNodes] = useState(false);
  if (!p) return null;
  const c = p.data;
  const guests = allNodes || !c.node ? c.guests : c.guests.filter((g) => g.node === c.node);
  const attention = guests.filter((g) => ["missing", "stale", "name_mismatch"].includes(g.state) || (g.state === "not_in_job" && !g.template)).length;
  return (
    <Section
      title={`Backup coverage · ${attention ? `${attention} of ${guests.length} guests need attention` : `${guests.length} guests`} · updated ${relativeTime(p.collected_at)}`}
      actions={
        c.node ? (
          <label className="flex items-center gap-2 text-xs text-zinc-500">
            <input type="checkbox" checked={allNodes} onChange={(e) => setAllNodes(e.target.checked)} />
            all nodes of the cluster
          </label>
        ) : undefined
      }
    >
      {c.error && <ErrorBox error={c.error} />}
      <div className="mb-3 space-y-1 text-sm">
        {c.storages.length === 0 && <p className="text-zinc-500">No storage of type Proxmox Backup Server configured.</p>}
        {c.storages.map((s) => (
          <p key={s.storage}>
            Storage <span className="font-medium">{s.storage}</span> → {s.server} / {s.datastore}
            {s.namespace ? ` (namespace ${s.namespace})` : ""}:{" "}
            {s.pbs_server ? (
              <span className={s.datastore_found ? good : warnCls}>
                {s.pbs_server} (matched by {s.matched_by}){s.datastore_found ? "" : ", datastore not found"}
              </span>
            ) : (
              <span className={warnCls}>not a monitored Proxmox Backup Server – add it to check its backups</span>
            )}
          </p>
        ))}
        <p className="text-xs text-zinc-500">Outdated after {c.max_age_hours} h. Issues are raised on the node a guest runs on.</p>
      </div>
      <CoverageTable guests={guests} />
      {c.orphans.length > 0 && (
        <details className="mt-3 text-sm">
          <summary className="cursor-pointer text-zinc-500">
            {c.orphans.length} backup groups on the PBS without a guest in this cluster ({formatBytes(c.orphans.reduce((n, o) => n + (o.size_bytes ?? 0), 0))} newest snapshots)
          </summary>
          <table className="table-base tabular mt-2">
            <thead>
              <tr>
                <th>Group</th>
                <th>Comment</th>
                <th>Newest backup</th>
                <th className="text-right">Snapshots</th>
                <th className="text-right">Size</th>
              </tr>
            </thead>
            <tbody>
              {c.orphans.map((o) => (
                <tr key={`${o.pbs_server}-${o.datastore}-${o.namespace}-${o.group}`}>
                  <td>{o.pbs_server} / {o.datastore}{o.namespace ? `/${o.namespace}` : ""} / {o.group}</td>
                  <td>{o.comment ?? "–"}</td>
                  <td><When ts={o.last_backup} /></td>
                  <td className="text-right">{o.count}</td>
                  <td className="text-right">{formatBytes(o.size_bytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </details>
      )}
    </Section>
  );
}

function CoverageTable({ guests }: { guests: CoverageGuest[] }) {
  const order: CoverageState[] = ["missing", "stale", "name_mismatch", "not_in_job", "unmonitored", "other_storage", "ok", "ignored"];
  const [rows, sort] = useSort(
    guests,
    {
      vmid: (g) => g.vmid, name: (g) => g.name, node: (g) => g.node, state: (g) => order.indexOf(g.state) + (g.template ? 0.5 : 0),
      last: (g) => Math.max(0, ...g.targets.map((x) => x.last_backup ?? 0)) || null,
    },
    { key: "state", dir: "asc" },
  );
  if (guests.length === 0) return <EmptyState title="No guests" />;
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="vmid" numeric>ID</SortTh>
            <SortTh sort={sort} k="name">Guest</SortTh>
            <SortTh sort={sort} k="node">Node</SortTh>
            <th>Backup job</th>
            <SortTh sort={sort} k="state">Coverage</SortTh>
            <SortTh sort={sort} k="last">Newest backup</SortTh>
            <th>Details</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((g) => {
            const [label, cls] = STATE_LABEL[g.state] ?? [g.state, ""];
            const last = Math.max(0, ...g.targets.map((x) => x.last_backup ?? 0)) || null;
            return (
              <tr key={g.vmid} className={g.template ? "text-zinc-400" : ""}>
                <td className="text-right">{g.vmid}</td>
                <td className="font-medium">
                  {g.name}
                  <span className="ml-1 text-xs font-normal text-zinc-500">{g.kind === "lxc" ? "container" : g.template ? "template" : "VM"}</span>
                </td>
                <td className="text-xs">{g.node}</td>
                <td className="text-xs">{g.jobs.length ? g.jobs.join(", ") : "–"}</td>
                <td className={g.template && g.state === "not_in_job" ? muted : cls}>{label}</td>
                <td>{last ? <When ts={last} /> : "–"}</td>
                <td className="text-xs text-zinc-500">{g.state === "ok" ? g.targets.map((x) => `${x.pbs_server ?? x.storage}: ${x.group}${x.count ? ` (${x.count})` : ""}`).join(", ") : g.message}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
