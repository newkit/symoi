import { useEffect, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { Search } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { MacTrace, TracedMac } from "../api/types";
import { EmptyState, ErrorBox, PageHeader, Section, Spinner } from "../components/ui";
import { formatDateTime, relativeTime } from "../lib/format";
import { macLocation, parseMacQuery, portLabel } from "../lib/macs";

function TracedMacCard({ t }: { t: TracedMac }) {
  const here = macLocation(t);
  return (
    <Section
      title={
        <span className="font-mono" data-testid="traced-mac">
          {t.mac}
        </span>
      }
    >
      <div className="mb-3 text-sm" data-testid="mac-location">
        {here ? (
          <>
            Now on{" "}
            <Link to={`/servers/${here.server_id}?tab=macs`} className="font-medium text-blue-700 hover:underline dark:text-blue-300">
              {here.server_name}
            </Link>{" "}
            port <span className="font-medium">{portLabel(here)}</span>
            <span className="text-zinc-500"> · since {relativeTime(here.first_seen)}</span>
          </>
        ) : t.last_seen ? (
          <span className="text-zinc-500">Not seen in the latest MAC tables · last seen {relativeTime(t.last_seen)}</span>
        ) : (
          <span className="text-zinc-500">Never seen by any device.</span>
        )}
        {t.owners.length > 0 && (
          <div className="mt-1 text-xs text-zinc-500">
            Interface of{" "}
            {t.owners.map((o, i) => (
              <span key={`${o.server_id}|${o.interface}`}>
                {i > 0 && ", "}
                <Link to={`/servers/${o.server_id}`} className="text-blue-700 hover:underline dark:text-blue-300">
                  {o.server_name}
                </Link>{" "}
                {o.interface}
              </span>
            ))}
          </div>
        )}
        {t.ips.length > 0 && (
          <div className="mt-1 text-xs text-zinc-500">
            IP: {[...new Set(t.ips.map((i) => i.ip))].join(", ")}
            <span> (ARP of {[...new Set(t.ips.map((i) => i.server_name))].join(", ")})</span>
          </div>
        )}
      </div>
      {t.sightings.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Device</th>
                <th>Port</th>
                <th>VLAN</th>
                <th className="text-right">MACs on port</th>
                <th>First seen</th>
                <th>Last seen</th>
              </tr>
            </thead>
            <tbody>
              {t.sightings.map((s) => (
                <tr key={`${s.server_id}|${s.port}|${s.vlan}`} className={s.current ? "" : "text-zinc-400"}>
                  <td className="text-xs">
                    <Link to={`/servers/${s.server_id}`} className="text-blue-700 hover:underline dark:text-blue-300">
                      {s.server_name}
                    </Link>
                  </td>
                  <td className="whitespace-nowrap text-xs">
                    {s.port}
                    {s.access && <span className="ml-1 rounded bg-green-100 px-1 text-[10px] text-green-800 dark:bg-green-900/40 dark:text-green-300">access port</span>}
                    {s.current && !s.access && s.port_macs > 1 && <span className="ml-1 rounded bg-zinc-100 px-1 text-[10px] text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">uplink?</span>}
                  </td>
                  <td className="text-xs">{s.vlan ?? "–"}</td>
                  <td className="text-right text-xs">{s.current ? s.port_macs : "–"}</td>
                  <td className="text-xs" title={formatDateTime(s.first_seen)}>{relativeTime(s.first_seen)}</td>
                  <td className="text-xs" title={formatDateTime(s.last_seen)}>{s.current ? "now" : relativeTime(s.last_seen)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Section>
  );
}

export function MacTracePage() {
  const [params, setParams] = useSearchParams();
  const q = params.get("q") ?? "";
  const [input, setInput] = useState(q);
  const [result, setResult] = useState<MacTrace | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    setInput(q);
    if (!q) {
      setResult(null);
      setError(null);
      return;
    }
    const parsed = parseMacQuery(q);
    if ("error" in parsed) {
      setError(parsed.error);
      setResult(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .macTrace(q)
      .then((r) => !cancelled && setResult(r))
      .catch((e) => !cancelled && setError(errorMessage(e)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [q]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const parsed = parseMacQuery(input);
    if ("error" in parsed) {
      setError(parsed.error);
      return;
    }
    setParams({ q: input.trim() });
  };

  return (
    <div>
      <PageHeader
        title="MAC trace"
        subtitle="Where is a device connected? Searches the MAC address history of all switches (MAC address table task) and their ARP tables."
      />
      <form onSubmit={submit} className="mb-4 flex flex-wrap gap-2">
        <input
          className="input w-80"
          value={input}
          onChange={(e) => setInput(e.target.value)}
          placeholder="aa:bb:cc:dd:ee:ff, aabb.ccdd.eeff, part of a MAC or IPv4"
          aria-label="MAC or IP address"
          autoFocus
        />
        <button type="submit" className="btn-primary">
          <Search className="size-4" /> Trace
        </button>
      </form>
      {error && <ErrorBox error={error} />}
      {loading ? (
        <Spinner />
      ) : result ? (
        result.macs.length === 0 ? (
          <EmptyState title="No MAC address found">
            {result.kind === "ip" ? "No ARP table contains this IP address." : "No device has seen a matching MAC address within the retention period."}
          </EmptyState>
        ) : (
          <div className="space-y-4">
            {result.truncated && <p className="help">More addresses match – showing the first {result.macs.length}. Enter more digits.</p>}
            {result.macs.map((t) => (
              <TracedMacCard key={t.mac} t={t} />
            ))}
          </div>
        )
      ) : (
        !error && (
          <EmptyState title="Enter a MAC or IP address">
            MAC addresses are collected by the "MAC address table (SNMP)" task on switches (every 15 minutes). The access port is the current port with the
            fewest MAC addresses – uplinks carry many.
          </EmptyState>
        )
      )}
    </div>
  );
}
