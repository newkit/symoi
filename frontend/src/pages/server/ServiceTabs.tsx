import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import type { AccessLogUsage, WebServerInfo, FirewallData, FwGateway, PveGuest, PveNode, PveStorage, ProxmoxData, ResultPoint, Settings, WebCertificate, WebserverData } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { formatBytes, formatDateTime, formatDuration, formatNumber, relativeTime } from "../../lib/format";
import { useSort } from "../../lib/sort";
import { requestRate } from "../../lib/webUsage";
import type { TabProps } from "./ServerDetailPage";
import { StateBadge } from "./VirtTabs";
import { CoverageSection } from "./BackupTabs";

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

function Facts({ items }: { items: [string, ReactNode][] }) {
  return (
    <dl className="grid gap-x-8 gap-y-3 sm:grid-cols-2 lg:grid-cols-4">
      {items.map(([k, v]) => (
        <div key={k}>
          <dt className="text-xs font-medium uppercase tracking-wide text-zinc-400">{k}</dt>
          <dd className="mt-0.5 text-sm font-medium break-words">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

const pctOf = (used: number | null, total: number | null) => (used != null && total ? (used * 100) / total : null);
const good = "text-emerald-700 dark:text-emerald-400";
const bad = "font-medium text-red-600 dark:text-red-400";
const warnCls = "font-medium text-amber-600 dark:text-amber-400";

function YesNo({ v, yes = "yes", no = "no", badWhenNo = false }: { v: boolean | null; yes?: string; no?: string; badWhenNo?: boolean }) {
  if (v == null) return <span className="text-zinc-400">–</span>;
  return <span className={v ? good : badWhenNo ? bad : "text-zinc-500"}>{v ? yes : no}</span>;
}

// ---------------- Proxmox VE ----------------
export function ProxmoxTab({ detail, t }: TabProps) {
  const p = detail.latest.proxmox as ResultPoint<ProxmoxData> | undefined;
  if (!p) return <NoData what="Proxmox VE" />;
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="Proxmox VE (pvesh) is not installed on this server" />
      </Section>
    );
  const guests = d.guests.filter((g) => !g.template);
  const last = d.backups.find((b) => b.status !== "running");
  return (
    <div className="space-y-4">
      <Section title={`Proxmox VE · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        <Facts
          items={[
            ["Version", d.version ?? "–"],
            ["Node", d.node ?? "–"],
            ["Cluster", d.cluster_name ? <>{d.cluster_name} · <YesNo v={d.quorate} yes="quorate" no="no quorum" badWhenNo /></> : "standalone"],
            ["Guests running", `${guests.filter((g) => g.status === "running").length} of ${guests.length}`],
            [
              "Last backup job",
              last ? (
                <span className={last.status === "OK" ? good : bad} title={last.starttime ? formatDateTime(new Date(last.starttime * 1000).toISOString()) : undefined}>
                  {last.status}
                  {last.starttime ? ` · ${relativeTime(new Date(last.starttime * 1000).toISOString())}` : ""}
                </span>
              ) : (
                "none on this node"
              ),
            ],
          ]}
        />
      </Section>
      {d.nodes.length > 0 && (
        <Section title={`Nodes (${d.nodes.length})`}>
          <PveNodeTable nodes={d.nodes} t={t} />
        </Section>
      )}
      <Section title={`VMs and containers (${guests.length}${d.guests.length > guests.length ? ` + ${d.guests.length - guests.length} templates` : ""})`}>
        {d.guests.length === 0 ? <EmptyState title="No guests" /> : <PveGuestTable guests={d.guests} t={t} />}
      </Section>
      {d.storages.length > 0 && (
        <Section title={`Storages (${d.storages.length})`}>
          <PveStorageTable storages={d.storages} t={t} />
        </Section>
      )}
      <CoverageSection detail={detail} />
      {d.backups.length > 0 && (
        <Section title="Backup jobs (vzdump) of this node">
          <table className="table-base tabular">
            <thead>
              <tr>
                <th>Started</th>
                <th className="text-right">Duration</th>
                <th>Guest</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {d.backups.map((b, i) => (
                <tr key={i}>
                  <td>{b.starttime ? formatDateTime(new Date(b.starttime * 1000).toISOString()) : "–"}</td>
                  <td className="text-right">{b.starttime && b.endtime ? formatDuration(b.endtime - b.starttime) : "–"}</td>
                  <td>{b.id || "all"}</td>
                  <td className={b.status === "OK" ? good : b.status === "running" ? "text-zinc-500" : bad}>{b.status}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Section>
      )}
    </div>
  );
}

function PveNodeTable({ nodes, t }: { nodes: PveNode[]; t: Settings }) {
  const [rows, sort] = useSort(
    nodes,
    { name: (n) => n.name, online: (n) => n.online, cpu: (n) => n.cpu_percent, mem: (n) => pctOf(n.mem_bytes, n.maxmem_bytes), uptime: (n) => n.uptime_seconds },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Node</SortTh>
            <SortTh sort={sort} k="online">State</SortTh>
            <SortTh sort={sort} k="cpu" defaultDir="desc" className="w-48">CPU</SortTh>
            <SortTh sort={sort} k="mem" defaultDir="desc" className="w-56">Memory</SortTh>
            <SortTh sort={sort} k="uptime" numeric>Uptime</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((n) => (
            <tr key={n.name}>
              <td className="font-medium">{n.name}</td>
              <td>
                <StateBadge state={n.online ? "online" : "offline"} ok={["online"]} bad={["offline"]} />
              </td>
              <td>{n.online ? <UsageBar percent={n.cpu_percent} warn={t.memory_warn} crit={t.memory_crit} /> : "–"}</td>
              <td>
                {n.online && n.maxmem_bytes ? (
                  <div title={`${formatBytes(n.mem_bytes)} of ${formatBytes(n.maxmem_bytes)}`}>
                    <UsageBar percent={pctOf(n.mem_bytes, n.maxmem_bytes)} warn={t.memory_warn} crit={t.memory_crit} />
                  </div>
                ) : (
                  "–"
                )}
              </td>
              <td className="text-right">{n.uptime_seconds ? formatDuration(n.uptime_seconds) : "–"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PveGuestTable({ guests, t }: { guests: PveGuest[]; t: Settings }) {
  const [rows, sort] = useSort(
    guests,
    {
      vmid: (g) => g.vmid, name: (g) => g.name, kind: (g) => g.kind, node: (g) => g.node, status: (g) => (g.template ? "template" : g.status),
      cpu: (g) => (g.status === "running" ? g.cpu_percent : null), mem: (g) => (g.status === "running" ? g.mem_bytes : null), uptime: (g) => g.uptime_seconds || null,
    },
    { key: "vmid", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="vmid" numeric>ID</SortTh>
            <SortTh sort={sort} k="name">Name</SortTh>
            <SortTh sort={sort} k="kind">Type</SortTh>
            <SortTh sort={sort} k="node">Node</SortTh>
            <SortTh sort={sort} k="status">Status</SortTh>
            <SortTh sort={sort} k="cpu" numeric>CPU</SortTh>
            <SortTh sort={sort} k="mem" defaultDir="desc" className="w-56">Memory</SortTh>
            <SortTh sort={sort} k="uptime" numeric>Uptime</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((g) => {
            const running = g.status === "running";
            return (
              <tr key={`${g.kind}-${g.vmid ?? g.name}`} className={g.template ? "text-zinc-400" : ""}>
                <td className="text-right">{g.vmid ?? "–"}</td>
                <td className="font-medium">{g.name}</td>
                <td className="text-xs">{g.kind === "lxc" ? "container" : "VM"}</td>
                <td className="text-xs">{g.node}</td>
                <td>{g.template ? <span className="text-xs">template</span> : <StateBadge state={g.status} bad={[]} />}</td>
                <td className="text-right">{running && g.cpu_percent != null ? `${formatNumber(g.cpu_percent, 1)}%${g.maxcpu ? ` of ${g.maxcpu}` : ""}` : "–"}</td>
                <td>
                  {running && g.maxmem_bytes ? (
                    <div title={`${formatBytes(g.mem_bytes)} of ${formatBytes(g.maxmem_bytes)}`}>
                      <UsageBar percent={pctOf(g.mem_bytes, g.maxmem_bytes)} warn={t.memory_warn} crit={t.memory_crit} />
                    </div>
                  ) : (
                    <span className="text-xs text-zinc-400">{g.maxmem_bytes ? formatBytes(g.maxmem_bytes) : "–"}</span>
                  )}
                </td>
                <td className="text-right">{running && g.uptime_seconds ? formatDuration(g.uptime_seconds) : "–"}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function PveStorageTable({ storages, t }: { storages: PveStorage[]; t: Settings }) {
  const [rows, sort] = useSort(
    storages,
    {
      name: (s) => s.name, node: (s) => s.node, kind: (s) => s.kind, status: (s) => s.status, shared: (s) => s.shared,
      total: (s) => s.total_bytes, used: (s) => s.used_bytes, pct: (s) => pctOf(s.used_bytes, s.total_bytes),
    },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Storage</SortTh>
            <SortTh sort={sort} k="node">Node</SortTh>
            <SortTh sort={sort} k="kind">Type</SortTh>
            <SortTh sort={sort} k="status">Status</SortTh>
            <SortTh sort={sort} k="shared">Shared</SortTh>
            <SortTh sort={sort} k="total" numeric>Size</SortTh>
            <SortTh sort={sort} k="used" numeric>Used</SortTh>
            <SortTh sort={sort} k="pct" defaultDir="desc" className="w-48">Usage</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((s) => {
            const pct = pctOf(s.used_bytes, s.total_bytes);
            return (
              <tr key={`${s.node}/${s.name}`}>
                <td className="font-medium">{s.name}</td>
                <td className="text-xs">{s.node}</td>
                <td className="text-xs">{s.kind ?? "–"}</td>
                <td>
                  <StateBadge state={s.status} ok={["available"]} bad={["unknown", "unavailable"]} />
                </td>
                <td className="text-xs">{s.shared ? "yes" : "no"}</td>
                <td className="text-right">{s.total_bytes ? formatBytes(s.total_bytes) : "–"}</td>
                <td className="text-right">{s.total_bytes ? formatBytes(s.used_bytes) : "–"}</td>
                <td>{pct == null ? "–" : <UsageBar percent={pct} warn={t.disk_warn} crit={t.disk_crit} />}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

// ---------------- pfSense / OPNsense ----------------
export function FirewallTab({ detail, t }: TabProps) {
  const points = (["pfsense", "opnsense"] as const)
    .map((k) => detail.latest[k] as ResultPoint<FirewallData> | undefined)
    .filter((p): p is ResultPoint<FirewallData> => !!p && p.data.available);
  if (points.length === 0) {
    const any = detail.latest.pfsense ?? detail.latest.opnsense;
    return any ? (
      <Section>
        <EmptyState title="This server is neither pfSense nor OPNsense" />
      </Section>
    ) : (
      <NoData what="firewall" />
    );
  }
  return (
    <div className="space-y-4">
      {points.map((p) => (
        <FirewallView key={p.data.flavor} p={p} t={t} />
      ))}
    </div>
  );
}

function FirewallView({ p, t }: { p: ResultPoint<FirewallData>; t: Settings }) {
  const d = p.data;
  const name = d.flavor === "pfsense" ? "pfSense" : "OPNsense";
  const states = pctOf(d.states_current, d.states_limit);
  return (
    <>
      <Section title={`${name}${d.version ? ` ${d.version}` : ""} · updated ${relativeTime(p.collected_at)}`}>
        <Facts
          items={[
            ["Packet filter", <YesNo key="pf" v={d.pf_enabled} yes="enabled" no="disabled" badWhenNo />],
            ["Rules", d.rules == null ? "–" : String(d.rules)],
            [
              "State table",
              states == null ? (
                "–"
              ) : (
                <div title={`${d.states_current} of ${d.states_limit} states`}>
                  <UsageBar percent={states} warn={t.disk_warn} crit={t.disk_crit} />
                  <span className="text-xs font-normal text-zinc-500">
                    {formatNumber(d.states_current, 0)} of {formatNumber(d.states_limit, 0)}
                  </span>
                </div>
              ),
            ],
            ["CARP", d.carp.length === 0 ? "not configured" : d.carp.map((c) => `${c.interface}/${c.vhid}: ${c.state}`).join(", ")],
          ]}
        />
        {d.errors.length > 0 && (
          <details className="mt-3 text-xs text-zinc-500">
            <summary className="cursor-pointer">{d.errors.length} part(s) could not be collected</summary>
            <ul className="mt-1 list-disc pl-5">
              {d.errors.map((e, i) => (
                <li key={i}>{e}</li>
              ))}
            </ul>
          </details>
        )}
      </Section>
      <Section title={`Gateways${d.gateways ? ` (${d.gateways.length})` : ""}`}>
        {d.gateways == null ? <div className="text-sm text-zinc-500">Gateway status not available (needs sudo/become).</div> : <GatewayTable gateways={d.gateways} />}
      </Section>
      {d.carp.length > 0 && (
        <Section title="CARP virtual IPs">
          <table className="table-base">
            <thead>
              <tr>
                <th>Interface</th>
                <th>VHID</th>
                <th>State</th>
              </tr>
            </thead>
            <tbody>
              {d.carp.map((c) => (
                <tr key={`${c.interface}-${c.vhid}`}>
                  <td className="font-medium">{c.interface}</td>
                  <td>{c.vhid}</td>
                  <td>
                    <StateBadge state={c.state} ok={["MASTER", "BACKUP"]} bad={["INIT"]} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Section>
      )}
      {d.services && (
        <Section title={`Services (${d.services.filter((s) => s.running).length} of ${d.services.length} running)`}>
          <ServiceTable services={d.services} />
        </Section>
      )}
    </>
  );
}

function GatewayTable({ gateways }: { gateways: FwGateway[] }) {
  const [rows, sort] = useSort(
    gateways,
    { name: (g) => g.name, monitor: (g) => g.monitor, delay: (g) => g.delay_ms, loss: (g) => g.loss_percent, status: (g) => g.status },
    { key: "name", dir: "asc" },
  );
  if (gateways.length === 0) return <div className="text-sm text-zinc-500">No gateways configured.</div>;
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Gateway</SortTh>
            <SortTh sort={sort} k="monitor">Monitor IP</SortTh>
            <SortTh sort={sort} k="delay" numeric>Delay</SortTh>
            <SortTh sort={sort} k="loss" numeric>Loss</SortTh>
            <SortTh sort={sort} k="status">Status</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((g) => (
            <tr key={g.name}>
              <td className="font-medium">{g.name}</td>
              <td className="font-mono text-xs">{g.monitor ?? "–"}</td>
              <td className="text-right">{g.delay_ms == null ? "–" : `${formatNumber(g.delay_ms, 1)} ms`}</td>
              <td className={`text-right ${(g.loss_percent ?? 0) > 0 ? warnCls : ""}`}>{g.loss_percent == null ? "–" : `${formatNumber(g.loss_percent, 1)}%`}</td>
              <td className={g.status === "online" ? good : ["down", "force_down", "offline"].includes(g.status) ? bad : warnCls}>{g.status}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ServiceTable({ services }: { services: { name: string; description: string; running: boolean }[] }) {
  const [rows, sort] = useSort(services, { name: (s) => s.name, description: (s) => s.description, running: (s) => s.running }, { key: "running", dir: "asc" });
  return (
    <table className="table-base">
      <thead>
        <tr>
          <SortTh sort={sort} k="name">Service</SortTh>
          <SortTh sort={sort} k="description">Description</SortTh>
          <SortTh sort={sort} k="running">State</SortTh>
        </tr>
      </thead>
      <tbody>
        {rows.map((s) => (
          <tr key={s.name}>
            <td className="font-medium">{s.name}</td>
            <td className="text-xs text-zinc-500">{s.description}</td>
            <td>
              <StateBadge state={s.running ? "running" : "stopped"} bad={["stopped"]} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

// ---------------- Apache / nginx ----------------
export function WebserverTab({ detail }: TabProps) {
  const p = detail.latest.webserver as ResultPoint<WebserverData> | undefined;
  if (!p) return <NoData what="web server" />;
  if (p.data.servers.length === 0)
    return (
      <Section>
        <EmptyState title="Neither Apache nor nginx is installed on this server" />
      </Section>
    );
  return (
    <div className="space-y-4">
      {p.data.servers.map((w) => (
        <Section key={w.software} title={`${w.software === "nginx" ? "nginx" : "Apache httpd"}${w.version ? ` ${w.version}` : ""} · updated ${relativeTime(p.collected_at)}`}>
          <Facts
            items={[
              ["Process", <YesNo key="r" v={w.running} yes="running" no="not running" badWhenNo={w.enabled === true} />],
              ["Start at boot", <YesNo key="e" v={w.enabled} yes="enabled" no="disabled" />],
              [
                "Configuration test",
                w.config_ok == null ? <span className="text-zinc-400">{w.config_error ?? "–"}</span> : <YesNo v={w.config_ok} yes="OK" no="failed" badWhenNo />,
              ],
              ["Listening on", w.listen.length ? w.listen.join(", ") : "–"],
            ]}
          />
          {w.config_ok === false && w.config_error && <pre className="mt-3 overflow-x-auto rounded bg-red-50 p-2 text-xs text-red-800 dark:bg-red-950/40 dark:text-red-300">{w.config_error}</pre>}
          {w.vhosts.length > 0 && (
            <div className="mt-4">
              <div className="mb-1 text-xs font-medium uppercase tracking-wide text-zinc-400">Virtual hosts ({w.vhosts.length})</div>
              <div className="flex flex-wrap gap-1">
                {w.vhosts.map((v) => (
                  <span key={v} className="rounded bg-zinc-100 px-1.5 py-0.5 font-mono text-xs dark:bg-zinc-800">
                    {v}
                  </span>
                ))}
              </div>
            </div>
          )}
          {w.certificates.length > 0 && (
            <div className="mt-4">
              <div className="mb-1 text-xs font-medium uppercase tracking-wide text-zinc-400">TLS certificates</div>
              <CertTable certs={w.certificates} />
            </div>
          )}
          <WebLogFiles server={w} files={p.data.log_files ?? []} />
        </Section>
      ))}
      {p.data.servers.flatMap((w) => (w.usage ?? []).map((u) => <UsageSection key={`${w.software}-${u.path}`} software={w.software} u={u} />))}
      <p className="help">
        Configuration test, certificates and logs usually need sudo/become (root-only files). Usage statistics are computed from the newest lines of each access
        log (task parameter “Lines for usage statistics”).
      </p>
    </div>
  );
}

const STATUS_CLASS_COLORS: Record<string, string> = {
  "2xx": "bg-emerald-500",
  "3xx": "bg-sky-500",
  "4xx": "bg-amber-500",
  "5xx": "bg-red-500",
};

function UsageSection({ software, u }: { software: string; u: AccessLogUsage }) {
  const e5 = u.status_classes["5xx"] ?? 0;
  const e5pct = u.requests ? (e5 * 100) / u.requests : 0;
  const rate = requestRate(u.requests, u.period_seconds);
  const classes = Object.entries(u.status_classes).sort(([a], [b]) => a.localeCompare(b));
  return (
    <Section title={`Usage · ${software === "nginx" ? "nginx" : "Apache"} · ${u.path}`}>
      <Facts
        items={[
          ["Requests", `${formatNumber(u.requests, 0)}${u.lines > u.requests ? ` (of ${formatNumber(u.lines, 0)} lines)` : ""}`],
          ["Rate", rate ?? "–"],
          ["Traffic", formatBytes(u.bytes)],
          ["Clients", formatNumber(u.unique_clients, 0)],
          ["Period", u.first && u.last ? `${u.first} – ${u.last}` : "–"],
          ["Server errors (5xx)", <span key="e5" className={e5pct >= 25 ? bad : e5pct >= 5 ? warnCls : ""}>{u.requests ? `${formatNumber(e5pct, 1)}% (${e5})` : "–"}</span>],
        ]}
      />
      {u.requests > 0 && (
        <div className="mt-4">
          <div className="mb-1 text-xs font-medium uppercase tracking-wide text-zinc-400">Status codes</div>
          <div className="flex h-3 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800" role="img" aria-label="Status code distribution">
            {classes.map(([k, n]) => (
              <div key={k} className={STATUS_CLASS_COLORS[k] ?? "bg-zinc-400"} style={{ width: `${(n * 100) / u.requests}%` }} title={`${k}: ${n}`} />
            ))}
          </div>
          <div className="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-xs text-zinc-600 dark:text-zinc-400">
            {u.status_codes.map((c) => (
              <span key={c.code} className="inline-flex items-center gap-1">
                <span className={`size-2 rounded-full ${STATUS_CLASS_COLORS[`${c.code[0]}xx`] ?? "bg-zinc-400"}`} />
                {c.code}: {formatNumber(c.count, 0)}
              </span>
            ))}
          </div>
        </div>
      )}
      <div className="mt-4 grid gap-4 lg:grid-cols-2">
        <TopTable title="Top paths" rows={u.top_paths.map((p) => ({ key: p.path, requests: p.requests }))} total={u.requests} label="Path" />
        <TopTable title="Top clients" rows={u.top_clients.map((c) => ({ key: c.client, requests: c.requests }))} total={u.requests} label="Client" />
      </div>
    </Section>
  );
}

function TopTable({ title, rows, total, label }: { title: string; rows: { key: string; requests: number }[]; total: number; label: string }) {
  const [sorted, sort] = useSort(rows, { key: (r) => r.key, requests: (r) => r.requests }, { key: "requests", dir: "desc" });
  if (rows.length === 0) return null;
  return (
    <div>
      <div className="mb-1 text-xs font-medium uppercase tracking-wide text-zinc-400">{title}</div>
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="key">{label}</SortTh>
            <SortTh sort={sort} k="requests" numeric>Requests</SortTh>
          </tr>
        </thead>
        <tbody>
          {sorted.map((r) => (
            <tr key={r.key}>
              <td className="max-w-xs truncate font-mono text-xs" title={r.key}>
                {r.key}
              </td>
              <td className="text-right">
                {formatNumber(r.requests, 0)} <span className="text-xs text-zinc-500">({formatNumber((r.requests * 100) / (total || 1), 1)}%)</span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Access / error logs of one web server, linked to the Logs tab. */
function WebLogFiles({ server, files }: { server: WebServerInfo; files: NonNullable<WebserverData["log_files"]> }) {
  const paths = [...(server.access_logs ?? []), ...(server.error_logs ?? [])];
  const mine = files.filter((f) => paths.includes(f.path) || (!f.exists && f.error));
  if (mine.length === 0) return null;
  return (
    <div className="mt-4">
      <div className="mb-1 text-xs font-medium uppercase tracking-wide text-zinc-400">Log files</div>
      <ul className="space-y-1 text-sm">
        {mine.map((f) => (
          <li key={f.path} className="flex flex-wrap items-center gap-2">
            <span className="text-xs text-zinc-500">{(server.error_logs ?? []).includes(f.path) ? "error" : "access"}</span>
            {f.log_file_id ? (
              <Link className="font-mono text-xs text-sky-700 hover:underline dark:text-sky-300" to={`?tab=logs&log=${f.log_file_id}`}>
                {f.path}
              </Link>
            ) : (
              <span className="font-mono text-xs">{f.path}</span>
            )}
            {f.exists && <span className="text-xs text-zinc-500">{formatBytes(f.size)}{f.truncated ? " (tail)" : ""}</span>}
            {f.error_count > 0 && <span className={`text-xs ${bad}`}>{f.error_count} errors</span>}
            {f.warning_count > 0 && <span className={`text-xs ${warnCls}`}>{f.warning_count} warnings</span>}
            {f.error && <span className="text-xs text-zinc-400">{f.error}</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

function CertTable({ certs }: { certs: WebCertificate[] }) {
  const [rows, sort] = useSort(certs, { path: (c) => c.path, subject: (c) => c.subject, days: (c) => c.days_left }, { key: "days", dir: "asc" });
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="path">File</SortTh>
            <SortTh sort={sort} k="subject">Subject</SortTh>
            <SortTh sort={sort} k="days" numeric defaultDir="asc">Expires</SortTh>
          </tr>
        </thead>
        <tbody>
          {rows.map((c) => (
            <tr key={c.path}>
              <td className="font-mono text-xs break-all">{c.path}</td>
              <td className="text-xs">{c.error ? <span className="text-zinc-400">{c.error}</span> : (c.subject ?? "–")}</td>
              <td className={`text-right ${c.days_left == null ? "" : c.days_left < 7 ? bad : c.days_left < 30 ? warnCls : good}`} title={c.not_after ?? undefined}>
                {c.days_left == null ? "–" : c.days_left < 0 ? `expired ${-c.days_left} d ago` : `in ${c.days_left} d`}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
