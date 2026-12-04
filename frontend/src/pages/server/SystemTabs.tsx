import type { DiskHealthData, MdArray, ResultPoint, ServicesData, SmartDisk, ZPool } from "../../api/types";
import { EmptyState, ErrorBox, Section, UsageBar } from "../../components/ui";
import { SortTh } from "../../components/SortTh";
import { formatBytes, relativeTime } from "../../lib/format";
import { useSort } from "../../lib/sort";
import { diskProblems, type Level } from "../../lib/diskHealth";
import type { TabProps } from "./ServerDetailPage";
import { StateBadge } from "./VirtTabs";

function NoData({ what }: { what: string }) {
  return (
    <Section>
      <EmptyState title={`No ${what} data collected yet`}>Make sure a task of this kind exists and targets this server, then run it.</EmptyState>
    </Section>
  );
}

const levelCls: Record<Level, string> = {
  critical: "font-medium text-red-600 dark:text-red-400",
  warning: "font-medium text-amber-600 dark:text-amber-400",
};

// ---------------- systemd services ----------------
export function ServicesTab({ detail }: TabProps) {
  const p = detail.latest.services as ResultPoint<ServicesData> | undefined;
  if (!p) return <NoData what="service" />;
  const d = p.data;
  if (!d.available)
    return (
      <Section>
        <EmptyState title="systemd is not used on this server">{d.error}</EmptyState>
      </Section>
    );
  const shown = d.failed.filter((u) => !u.ignored);
  return (
    <div className="space-y-4">
      <Section title={`Failed units (${shown.length}) · system ${d.system_state ?? "?"} · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        {d.failed.length === 0 ? (
          <EmptyState title="No failed units" />
        ) : (
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead>
                <tr>
                  <th>Unit</th>
                  <th>State</th>
                  <th>Description</th>
                </tr>
              </thead>
              <tbody>
                {d.failed.map((u) => (
                  <tr key={u.unit} className={u.ignored ? "text-zinc-400" : ""}>
                    <td className="font-mono text-xs">
                      {u.unit}
                      {u.ignored && <span className="ml-2 font-sans text-zinc-500">ignored</span>}
                    </td>
                    <td>
                      <StateBadge state={u.sub} ok={[]} bad={["failed"]} />
                    </td>
                    <td className="text-xs">{u.description}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="help mt-2">
              Details on the server: <code className="font-mono">systemctl status &lt;unit&gt;</code>, <code className="font-mono">journalctl -u &lt;unit&gt;</code>. Reset a
              failed unit that is no longer relevant with <code className="font-mono">systemctl reset-failed &lt;unit&gt;</code> or add it to "Ignore failed units".
            </p>
          </div>
        )}
      </Section>
      <Section title={`Required services (${d.required.length})`}>
        {d.required.length === 0 ? (
          <EmptyState title="No required services configured">Add services that must be running (e.g. sshd, nginx) in the parameters of the "Systemd services" task.</EmptyState>
        ) : (
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead>
                <tr>
                  <th>Unit</th>
                  <th>State</th>
                  <th>At boot</th>
                  <th>Description</th>
                </tr>
              </thead>
              <tbody>
                {d.required.map((r) => (
                  <tr key={r.unit}>
                    <td className="font-mono text-xs">{r.unit}</td>
                    <td>
                      {r.load === "not-found" ? (
                        <span className={levelCls.critical}>not installed</span>
                      ) : r.load === "masked" ? (
                        <span className={levelCls.critical}>masked</span>
                      ) : (
                        <StateBadge state={r.active === "active" ? r.sub : `${r.active} (${r.sub})`} ok={["running", "exited", "listening", "waiting", "mounted"]} bad={[]} />
                      )}
                    </td>
                    <td className="text-xs">{r.enabled ?? "–"}</td>
                    <td className="text-xs">{r.description}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Section>
    </div>
  );
}

// ---------------- disk health ----------------
export function DiskHealthTab({ detail, t }: TabProps) {
  const p = detail.latest.disk_health as ResultPoint<DiskHealthData> | undefined;
  if (!p) return <NoData what="disk health" />;
  const d = p.data;
  return (
    <div className="space-y-4">
      <Section title={`Disks (${d.disks.length}) · updated ${relativeTime(p.collected_at)}`}>
        {d.error && <ErrorBox error={d.error} />}
        {!d.smartctl ? (
          <EmptyState title="smartctl is not installed">
            Install <code className="font-mono">smartmontools</code> (version 7 or newer) on the server and enable "use sudo" to see the SMART data of the disks.
          </EmptyState>
        ) : d.disks.length === 0 ? (
          <EmptyState title="No disks found">smartctl found no disks it can open – without sudo/root it cannot access them.</EmptyState>
        ) : (
          <DiskTable disks={d.disks} warn={d.temp_warn_c} crit={d.temp_crit_c} />
        )}
      </Section>
      {d.md.length > 0 && (
        <Section title={`Software RAID (${d.md.length})`}>
          <MdTable arrays={d.md} />
        </Section>
      )}
      {d.zpools.length > 0 && (
        <Section title={`ZFS pools (${d.zpools.length})`}>
          <PoolTable pools={d.zpools} warn={t.disk_warn} crit={t.disk_crit} />
        </Section>
      )}
    </div>
  );
}

function DiskTable({ disks, warn, crit }: { disks: SmartDisk[]; warn: number; crit: number }) {
  const [rows, sort] = useSort(
    disks,
    { name: (x) => x.name, temp: (x) => x.temperature_c, hours: (x) => x.power_on_hours, size: (x) => x.capacity_bytes },
    { key: "name", dir: "asc" },
  );
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <SortTh sort={sort} k="name">Disk</SortTh>
            <th>Model</th>
            <SortTh sort={sort} k="size" numeric>Size</SortTh>
            <th>SMART</th>
            <SortTh sort={sort} k="temp" numeric defaultDir="desc">Temp.</SortTh>
            <SortTh sort={sort} k="hours" numeric defaultDir="desc">Power on</SortTh>
            <th>Findings</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((x, i) => {
            const problems = diskProblems(x, warn, crit);
            return (
              // results stored before 0.0.39 may repeat a name (/dev/bus/0 behind a RAID controller)
              <tr key={`${x.name}|${x.device_type ?? ""}|${i}`}>
                <td className="font-mono text-xs">
                  {x.name}
                  {x.protocol && <span className="ml-1.5 font-sans text-zinc-500">{x.protocol}</span>}
                </td>
                <td className="text-xs">
                  {x.model ?? "–"}
                  {x.serial && <div className="text-zinc-500">{x.serial}</div>}
                </td>
                <td className="text-right">{formatBytes(x.capacity_bytes)}</td>
                <td>
                  {!x.smart_available ? (
                    <span className="text-xs text-zinc-500" title={x.error ?? undefined}>
                      not available
                    </span>
                  ) : x.passed === false ? (
                    <span className={levelCls.critical}>FAILED</span>
                  ) : x.passed ? (
                    <StateBadge state="passed" ok={["passed"]} />
                  ) : (
                    "?"
                  )}
                </td>
                <td className={`text-right ${x.temperature_c != null && x.temperature_c >= crit ? levelCls.critical : x.temperature_c != null && x.temperature_c >= warn ? levelCls.warning : ""}`}>
                  {x.temperature_c != null ? `${x.temperature_c} °C` : "–"}
                </td>
                <td className="text-right">{x.power_on_hours != null ? `${Math.round(x.power_on_hours / 24)} d` : "–"}</td>
                <td className="text-xs">
                  {problems.length === 0 ? (
                    <span className="text-zinc-500">{x.percentage_used != null ? `${x.percentage_used}% wear` : x.error ? x.error : "–"}</span>
                  ) : (
                    problems.map((pr) => (
                      <div key={pr.text} className={levelCls[pr.level]}>
                        {pr.text}
                      </div>
                    ))
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function MdTable({ arrays }: { arrays: MdArray[] }) {
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <th>Array</th>
            <th>Level</th>
            <th>State</th>
            <th>Disks</th>
            <th>Devices</th>
            <th>Sync</th>
          </tr>
        </thead>
        <tbody>
          {arrays.map((m) => (
            <tr key={m.name}>
              <td className="font-mono text-xs">{m.name}</td>
              <td className="text-xs">{m.level ?? "–"}</td>
              <td>{m.degraded ? <span className={levelCls.critical}>degraded</span> : <StateBadge state={m.state} ok={["active"]} />}</td>
              <td className="font-mono text-xs">
                {m.active_disks ?? "?"}/{m.raid_disks ?? "?"} {m.status && `[${m.status}]`}
              </td>
              <td className="text-xs">
                {m.devices.map((dev) => (
                  <span key={dev} className={`mr-1.5 ${m.failed_devices.includes(dev) ? levelCls.critical : ""}`}>
                    {dev}
                    {m.failed_devices.includes(dev) && " (failed)"}
                  </span>
                ))}
              </td>
              <td className="text-xs">{m.sync_action ? `${m.sync_action}${m.sync_progress != null ? ` ${m.sync_progress}%` : ""}` : "–"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PoolTable({ pools, warn, crit }: { pools: ZPool[]; warn: number; crit: number }) {
  return (
    <div className="overflow-x-auto">
      <table className="table-base tabular">
        <thead>
          <tr>
            <th>Pool</th>
            <th>Health</th>
            <th className="text-right">Size</th>
            <th className="text-right">Free</th>
            <th className="w-48">Used</th>
            <th className="text-right">Fragmentation</th>
          </tr>
        </thead>
        <tbody>
          {pools.map((z) => (
            <tr key={z.name}>
              <td className="font-mono text-xs">{z.name}</td>
              <td>{z.health === "ONLINE" ? <StateBadge state="ONLINE" ok={["ONLINE"]} /> : <span className={levelCls.critical}>{z.health}</span>}</td>
              <td className="text-right">{formatBytes(z.size_bytes)}</td>
              <td className="text-right">{formatBytes(z.free_bytes)}</td>
              <td>
                <UsageBar percent={z.capacity_percent} warn={warn} crit={crit} />
              </td>
              <td className="text-right">{z.fragmentation_percent != null ? `${z.fragmentation_percent}%` : "–"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
