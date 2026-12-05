import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { CheckCircle2, KeyRound, Loader2, Lock, Network, Pencil, Plug, Plus, Server as ServerIcon, Trash2, XCircle } from "lucide-react";
import { useAuth } from "../components/Auth";
import { api, errorMessage } from "../api/client";
import type { AuthMethod, DeviceType, Group, Platform, ProbeResult, Server, ServerInput, SshKey, Task, TaskKindInfo } from "../api/types";
import { SnmpFields } from "../components/SnmpFields";
import { PLATFORM_LABELS, type SnmpForm, deviceAccessError, snmpAuthLabel, snmpForm, snmpInput, validateSnmp } from "../lib/snmp";
import { ServerSetupSection } from "../components/ServerSetupSection";
import { defaultTaskSelection, selectionChanges } from "../lib/serverSetup";
import { taskAppliesTo } from "../lib/runSelection";
import { GroupsSection } from "../components/GroupsSection";
import { useAsync } from "../lib/useAsync";
import { ConfirmDialog, Modal } from "../components/Modal";
import { useToast } from "../components/Toast";
import { EmptyState, ErrorBox, PageHeader, Spinner, Toggle } from "../components/ui";

type TestResult = { success: boolean; message: string } | "pending";

function TestResultView({ r }: { r: TestResult | undefined }) {
  if (!r) return null;
  if (r === "pending")
    return (
      <div className="flex items-center gap-2 text-sm text-zinc-500">
        <Loader2 className="size-4 animate-spin" /> Testing connection…
      </div>
    );
  return (
    <div
      className={`flex items-start gap-2 rounded-md border p-2 text-sm ${
        r.success
          ? "border-green-200 bg-green-50 text-green-800 dark:border-green-900/60 dark:bg-green-950/40 dark:text-green-200"
          : "border-red-200 bg-red-50 text-red-800 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-200"
      }`}
    >
      {r.success ? <CheckCircle2 className="mt-0.5 size-4 shrink-0" /> : <XCircle className="mt-0.5 size-4 shrink-0" />}
      <pre className="min-w-0 flex-1 font-sans whitespace-pre-wrap break-words">{r.message || (r.success ? "Connection OK" : "Connection failed")}</pre>
    </div>
  );
}

interface FormState {
  name: string;
  hostname: string;
  port: string;
  username: string;
  auth_method: AuthMethod;
  password: string;
  ssh_key_id: string;
  use_become: boolean;
  enabled: boolean;
  description: string;
  group_ids: number[];
  device_type: DeviceType;
  platform: Platform;
  snmp: SnmpForm;
  /** log in over SSH (always for servers; optional for switches) */
  ssh: boolean;
}

function toForm(s: Server | null): FormState {
  return {
    device_type: s?.device_type ?? "server",
    platform: s?.platform ?? "",
    snmp: snmpForm(s?.snmp ?? null),
    ssh: s ? s.device_type !== "switch" || s.username !== "" : true,
    name: s?.name ?? "",
    hostname: s?.hostname ?? "",
    port: String(s?.port ?? 22),
    username: s?.username ?? "root",
    auth_method: s?.auth_method ?? "key",
    password: "",
    ssh_key_id: s?.ssh_key_id != null ? String(s.ssh_key_id) : "",
    use_become: s?.use_become ?? false,
    enabled: s?.enabled ?? true,
    description: s?.description ?? "",
    group_ids: s?.group_ids ?? [],
  };
}

function ServerFormModal({
  server,
  open,
  keys,
  groups,
  onClose,
  onSaved,
  snmpDefaultSet,
}: {
  server: Server | null;
  open: boolean;
  keys: SshKey[];
  groups: Group[];
  snmpDefaultSet: boolean | null;
  onClose: () => void;
  onSaved: (s: Server) => void;
}) {
  const [f, setF] = useState<FormState>(() => toForm(server));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [test, setTest] = useState<TestResult | undefined>();
  const [caps, setCaps] = useState<string[] | null>(server?.capabilities ?? null);
  const [probe, setProbe] = useState<ProbeResult | "pending" | null>(null);
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [kinds, setKinds] = useState<TaskKindInfo[]>([]);
  const [overrides, setOverrides] = useState<Record<number, boolean>>({});
  // new servers: selection follows the capabilities; existing ones: current assignment until changed
  const [suggest, setSuggest] = useState(!server);
  const [runNow, setRunNow] = useState(true);
  const toast = useToast();

  useEffect(() => {
    if (!open) return;
    setF(toForm(server));
    setError(null);
    setTest(undefined);
    setCaps(server?.capabilities ?? null);
    setProbe(null);
    setOverrides({});
    setSuggest(!server);
    setRunNow(true);
    setTasks(null);
    let cancelled = false;
    Promise.all([api.listTasks(), api.listTaskKinds()])
      .then(([t, k]) => {
        if (cancelled) return;
        setTasks(t);
        setKinds(k);
      })
      .catch((e) => !cancelled && setError(`Could not load tasks: ${errorMessage(e)}`));
    return () => {
      cancelled = true;
    };
  }, [open, server]);

  const isSwitch = f.device_type === "switch";
  // capabilities the task selection is based on: switches and SNMP are derived
  const derived = (c: string[] | null) => (c ?? []).filter((x) => x !== "switch" && x !== "snmp" && x !== "ssh");
  const sshOn = !isSwitch || f.ssh;
  const selCaps: string[] | null = isSwitch
    ? ["switch", ...(f.snmp.enabled ? ["snmp"] : []), ...(f.ssh ? ["ssh"] : [])]
    : caps === null
      ? null
      : [...derived(caps), ...(f.snmp.enabled ? ["snmp"] : [])];
  const ref = { id: server?.id ?? -1, group_ids: f.group_ids };
  const base: Record<number, boolean> = !tasks
    ? {}
    : suggest
      ? defaultTaskSelection(tasks, kinds, ref, selCaps)
      : Object.fromEntries(tasks.map((t) => [t.id, taskAppliesTo(t, ref)]));
  const selected = { ...base, ...overrides };
  const changeCaps = (c: string[] | null) => {
    setCaps(c);
    setSuggest(true);
  };

  const set = <K extends keyof FormState>(k: K, v: FormState[K]) => setF((x) => ({ ...x, [k]: v }));
  const setType = (t: DeviceType) => {
    // a new switch starts with SNMP only; SSH can be added
    setF((x) => ({
      ...x,
      device_type: t,
      snmp: t === "switch" && !server ? { ...x.snmp, enabled: true } : x.snmp,
      ssh: t === "server" ? true : server ? x.ssh && server.username !== "" : false,
      // the new-server default "root" is no switch login
      username: !server && t === "switch" && x.username === "root" ? "admin" : !server && t === "server" && x.username === "admin" ? "root" : x.username,
    }));
    setSuggest(true);
  };

  const validate = (connectionOnly = false): string | null => {
    if (!connectionOnly && !f.name.trim()) return "Name is required";
    if (!f.hostname.trim()) return "Hostname is required";
    if (!connectionOnly) {
      const e = validateSnmp(f.snmp, server?.snmp ?? null) ?? deviceAccessError(isSwitch, f.ssh, f.snmp.enabled);
      if (e) return e;
    }
    if (!sshOn) return null;
    if (!f.username.trim()) return "User is required";
    const port = Number(f.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return "Port must be between 1 and 65535";
    if (f.auth_method === "key" && !f.ssh_key_id) return "Select an SSH key";
    if (f.auth_method === "password" && !server && !f.password) return "Password is required";
    if (f.auth_method === "password" && server && !server.has_password && !f.password) return "Password is required";
    return null;
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const v = validate();
    if (v) {
      setError(v);
      return;
    }
    const body: ServerInput = {
      name: f.name.trim(),
      hostname: f.hostname.trim(),
      port: Number(f.port),
      username: f.username.trim(),
      auth_method: f.auth_method,
      // on PUT an empty/null password keeps the existing one
      password: f.password ? f.password : null,
      ssh_key_id: f.auth_method === "key" && f.ssh_key_id ? Number(f.ssh_key_id) : null,
      use_become: f.use_become,
      enabled: f.enabled,
      description: f.description,
      group_ids: f.group_ids,
      ...(caps !== null && !isSwitch ? { capabilities: derived(caps) } : {}),
      device_type: f.device_type,
      platform: isSwitch ? f.platform : "",
      snmp: snmpInput(f.snmp),
    };
    if (isSwitch) body.use_become = false;
    if (!sshOn) {
      // no SSH: an empty user switches it off (the stored password is kept)
      body.username = "";
      body.auth_method = "password";
      body.password = null;
      body.ssh_key_id = null;
    }
    setSaving(true);
    setError(null);
    try {
      const saved = server ? await api.updateServer(server.id, body) : await api.createServer(body);
      // assign exactly the selected tasks (same mechanism as the server's Tasks tab)
      const changes = tasks ? selectionChanges(tasks, saved, selected) : [];
      const failed: string[] = [];
      for (const c of changes) {
        try {
          await api.setServerTask(saved.id, c.task.id, c.runs);
        } catch (e) {
          failed.push(`${c.task.name}: ${errorMessage(e)}`);
        }
      }
      let queued = 0;
      if (!server && runNow && saved.enabled) queued = (await api.runServer(saved.id).catch(() => ({ queued: 0 }))).queued;
      const n = tasks ? tasks.filter((t) => selected[t.id]).length : 0;
      toast.success(
        `${server ? `Device "${saved.name}" updated` : `Device "${saved.name}" added`} · ${n} task${n === 1 ? "" : "s"} assigned${queued ? ` · ${queued} started` : ""}`,
      );
      if (failed.length) toast.error(`Some task assignments failed: ${failed.join("; ")}`);
      onSaved(saved);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const runProbe = async () => {
    // the name is not needed to connect
    const v = validate(true);
    if (v) {
      setError(v);
      return;
    }
    setError(null);
    setProbe("pending");
    try {
      const r = await api.probeServer({
        name: f.name.trim() || f.hostname.trim(),
        hostname: f.hostname.trim(),
        port: Number(f.port),
        username: f.username.trim(),
        auth_method: f.auth_method,
        password: f.password || null,
        ssh_key_id: f.auth_method === "key" && f.ssh_key_id ? Number(f.ssh_key_id) : null,
        use_become: f.use_become,
        server_id: server?.id ?? null,
      });
      setProbe(r);
      if (r.success && r.capabilities) changeCaps([...r.capabilities].sort());
    } catch (err) {
      setProbe({ success: false, message: errorMessage(err), capabilities: null });
    }
  };

  const runTest = async () => {
    if (!server) return;
    setTest("pending");
    try {
      setTest(await api.testServer(server.id));
    } catch (err) {
      setTest({ success: false, message: errorMessage(err) });
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={server ? `Edit device ${server.name}` : "Add device"}
      size="lg"
      footer={
        <>
          {server && (
            <button type="button" className="btn-secondary mr-auto" onClick={runTest} disabled={test === "pending"} title="Tests the saved configuration">
              <Plug className="size-4" /> Test connection
            </button>
          )}
          <button type="button" className="btn-secondary" onClick={onClose} disabled={saving}>
            Cancel
          </button>
          <button type="submit" form="server-form" className="btn-primary" disabled={saving}>
            {saving ? "Saving…" : server ? "Save" : "Add device"}
          </button>
        </>
      }
    >
      <form id="server-form" onSubmit={submit} className="grid gap-4 sm:grid-cols-6">
        {error && (
          <div className="sm:col-span-6">
            <ErrorBox error={error} />
          </div>
        )}
        <fieldset className="sm:col-span-6">
          <legend className="label">Device type</legend>
          <div className="flex flex-wrap gap-2">
            {(
              [
                ["server", "Server (SSH / Ansible)", ServerIcon],
                ["switch", "Switch (SSH / SNMP)", Network],
              ] as const
            ).map(([t, label, Icon]) => (
              <label
                key={t}
                className={`flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm ${
                  f.device_type === t ? "border-blue-500 bg-blue-50 text-blue-800 dark:bg-blue-950/40 dark:text-blue-200" : "border-zinc-300 dark:border-zinc-700"
                }`}
              >
                <input type="radio" name="device-type" className="sr-only" checked={f.device_type === t} onChange={() => setType(t)} />
                <Icon className="size-4" /> {label}
              </label>
            ))}
          </div>
        </fieldset>
        <div className="sm:col-span-3">
          <label className="label" htmlFor="s-name">
            Name
          </label>
          <input id="s-name" className="input" value={f.name} onChange={(e) => set("name", e.target.value)} placeholder="web-01" required autoFocus />
        </div>
        <div className="sm:col-span-3">
          <label className="label" htmlFor="s-host">
            Hostname / IP
          </label>
          <input id="s-host" className="input" value={f.hostname} onChange={(e) => set("hostname", e.target.value)} placeholder="web-01.example.com" required />
        </div>
        {isSwitch && (
          <div className="sm:col-span-6">
            <label className="label" htmlFor="s-platform">
              Platform
            </label>
            <select id="s-platform" className="input" value={f.platform} onChange={(e) => set("platform", e.target.value as Platform)}>
              {(Object.keys(PLATFORM_LABELS) as Platform[]).map((p) => (
                <option key={p} value={p}>
                  {PLATFORM_LABELS[p]}
                </option>
              ))}
            </select>
            <p className="help">Used by the switch features that need the CLI later; SNMP works on any platform. The SNMP task shows what it recognized.</p>
          </div>
        )}
        {isSwitch && (
          <div className="sm:col-span-6">
            <Toggle
              checked={f.ssh}
              onChange={(v) => setF((x) => ({ ...x, ssh: v, username: v && !x.username ? "admin" : x.username }))}
              label="Log in over SSH"
              help="Read-only show commands for the hardware status (Lenovo CNOS) and the MAC table, and the console. Off: Symoi never logs in to the switch."
            />
          </div>
        )}
        {sshOn && <>
        <div className="sm:col-span-2">
          <label className="label" htmlFor="s-port">
            SSH port
          </label>
          <input id="s-port" className="input" type="number" min={1} max={65535} value={f.port} onChange={(e) => set("port", e.target.value)} />
        </div>
        <div className="sm:col-span-4">
          <label className="label" htmlFor="s-user">
            User
          </label>
          <input id="s-user" className="input" value={f.username} onChange={(e) => set("username", e.target.value)} required autoComplete="off" />
        </div>
        <fieldset className="sm:col-span-6">
          <legend className="label">Authentication</legend>
          <div className="flex gap-2">
            {(
              [
                ["key", "SSH key", KeyRound],
                ["password", "Password", Lock],
              ] as const
            ).map(([m, label, Icon]) => (
              <label
                key={m}
                className={`flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm ${
                  f.auth_method === m ? "border-blue-500 bg-blue-50 text-blue-800 dark:bg-blue-950/40 dark:text-blue-200" : "border-zinc-300 dark:border-zinc-700"
                }`}
              >
                <input type="radio" name="auth" className="sr-only" checked={f.auth_method === m} onChange={() => set("auth_method", m)} />
                <Icon className="size-4" /> {label}
              </label>
            ))}
          </div>
        </fieldset>
        {f.auth_method === "key" && (
          <div className="sm:col-span-6">
            <label className="label" htmlFor="s-key">
              SSH key
            </label>
            <select id="s-key" className="input" value={f.ssh_key_id} onChange={(e) => set("ssh_key_id", e.target.value)}>
              <option value="">– select a key –</option>
              {keys.map((k) => (
                <option key={k.id} value={k.id}>
                  {k.name} ({k.key_type}, {k.fingerprint.slice(0, 20)}…)
                </option>
              ))}
            </select>
            {keys.length === 0 && (
              <p className="help">
                No SSH keys yet.{" "}
                <Link to="/settings" className="text-blue-600 hover:underline dark:text-blue-400">
                  Add or generate one in Settings
                </Link>
                .
              </p>
            )}
          </div>
        )}
        <div className="sm:col-span-6">
          <label className="label" htmlFor="s-pass">
            Password {f.auth_method === "key" && <span className="font-normal text-zinc-500">(optional, used as sudo password)</span>}
          </label>
          <input
            id="s-pass"
            className="input"
            type="password"
            autoComplete="new-password"
            value={f.password}
            onChange={(e) => set("password", e.target.value)}
            placeholder={server?.has_password ? "•••••••• (unchanged)" : ""}
          />
          {server?.has_password && <p className="help">A password is stored. Leave empty to keep the existing password.</p>}
        </div>
        {!isSwitch && <div className="space-y-3 sm:col-span-6">
          <Toggle checked={f.use_become} onChange={(v) => set("use_become", v)} label="Use sudo (become) for privileged steps" help="The become password is the login password, if one is set." />
        </div>}
        </>}
        <SnmpFields f={f.snmp} stored={server?.snmp ?? null} isSwitch={isSwitch} defaultSet={snmpDefaultSet} onChange={(v) => set("snmp", v)} />
        <div className="sm:col-span-6">
          <Toggle checked={f.enabled} onChange={(v) => set("enabled", v)} label="Enabled" help="Disabled devices are not polled." />
        </div>
        <div className="sm:col-span-6">
          <label className="label" htmlFor="s-desc">
            Description
          </label>
          <textarea id="s-desc" className="input" rows={2} value={f.description} onChange={(e) => set("description", e.target.value)} />
        </div>
        {groups.length > 0 && (
          <fieldset className="sm:col-span-6">
            <legend className="label">Groups</legend>
            <div className="flex flex-wrap gap-1.5">
              {groups.map((g) => {
                const on = f.group_ids.includes(g.id);
                return (
                  <label
                    key={g.id}
                    className={`flex cursor-pointer items-center gap-1.5 rounded-full border px-2.5 py-1 text-sm ${on ? "border-blue-500 bg-blue-50 dark:bg-blue-950/40" : "border-zinc-200 dark:border-zinc-700"}`}
                  >
                    <input
                      type="checkbox"
                      className="size-3.5 accent-blue-600"
                      checked={on}
                      onChange={() => set("group_ids", on ? f.group_ids.filter((x) => x !== g.id) : [...f.group_ids, g.id])}
                    />
                    {g.name}
                  </label>
                );
              })}
            </div>
          </fieldset>
        )}
        <ServerSetupSection
          showCapabilities={!isSwitch}
          caps={caps}
          onCaps={changeCaps}
          canReset={!server}
          probe={probe}
          onProbe={() => void runProbe()}
          tasks={tasks}
          kinds={kinds}
          selected={selected}
          onToggleTask={(id) => setOverrides((o) => ({ ...o, [id]: !selected[id] }))}
          onReset={() => {
            setOverrides({});
            setSuggest(true);
          }}
        />
        {!server && (
          <div className="sm:col-span-6">
            <Toggle checked={runNow} onChange={setRunNow} label="Run the selected monitoring tasks right after adding" help="Otherwise they start with the next scheduler round." />
          </div>
        )}
        {server && (
          <div className="sm:col-span-6">
            <TestResultView r={test} />
          </div>
        )}
        <button type="submit" className="hidden" />
      </form>
    </Modal>
  );
}

export function ServersPage() {
  const { can } = useAuth();
  const isAdmin = can("admin");
  const servers = useAsync(() => api.listServers(), []);
  // SSH keys and changes: admins only
  const keys = useAsync(() => api.listSshKeys(), [], { enabled: isAdmin });
  const groups = useAsync(() => api.listGroups(), []);
  const snmpDefaults = useAsync(() => api.getSnmpDefaults(), [], { enabled: isAdmin });
  const [typeFilter, setTypeFilter] = useState<"" | DeviceType>("");
  const toast = useToast();
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState<Server | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [deleting, setDeleting] = useState<Server | null>(null);
  const [busy, setBusy] = useState(false);
  const [tests, setTests] = useState<Record<number, TestResult>>({});

  const keyName = useMemo(() => new Map((keys.data ?? []).map((k) => [k.id, k.name])), [keys.data]);
  const groupName = useMemo(() => new Map((groups.data ?? []).map((g) => [g.id, g.name])), [groups.data]);
  const list = useMemo(
    () => [...(servers.data ?? [])].filter((s) => !typeFilter || s.device_type === typeFilter).sort((a, b) => a.name.localeCompare(b.name)),
    [servers.data, typeFilter],
  );

  // deep link: /servers?edit=<id>
  useEffect(() => {
    const id = Number(params.get("edit"));
    if (!id || !servers.data) return;
    const s = servers.data.find((x) => x.id === id);
    if (s) {
      setEditing(s);
      setFormOpen(true);
    }
    setParams({}, { replace: true });
  }, [params, servers.data, setParams]);

  const openNew = () => {
    setEditing(null);
    setFormOpen(true);
  };

  const doDelete = async () => {
    if (!deleting) return;
    setBusy(true);
    try {
      await api.deleteServer(deleting.id);
      toast.success(`Device "${deleting.name}" deleted`);
      setDeleting(null);
      void servers.reload();
      void keys.reload();
      void groups.reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const test = async (s: Server) => {
    setTests((t) => ({ ...t, [s.id]: "pending" }));
    try {
      const r = await api.testServer(s.id);
      setTests((t) => ({ ...t, [s.id]: r }));
      if (r.success) toast.success(`${s.name}: connection OK`);
      else toast.error(`${s.name}: ${r.message || "connection failed"}`);
    } catch (e) {
      setTests((t) => ({ ...t, [s.id]: { success: false, message: errorMessage(e) } }));
      toast.error(errorMessage(e));
    }
  };

  return (
    <div>
      <PageHeader
        title="Devices"
        subtitle="Servers monitored via SSH / Ansible, switches via SNMP, and groups"
        actions={
          <div className="flex items-center gap-2">
            <select className="input w-auto py-1.5" value={typeFilter} onChange={(e) => setTypeFilter(e.target.value as "" | DeviceType)} aria-label="Device type">
              <option value="">All types</option>
              <option value="server">Servers</option>
              <option value="switch">Switches</option>
            </select>
            {isAdmin && (
              <button className="btn-primary" onClick={openNew}>
                <Plus className="size-4" /> Add device
              </button>
            )}
          </div>
        }
      />
      {servers.error && <ErrorBox error={servers.error} onRetry={() => void servers.reload()} />}
      {servers.loading && <Spinner />}
      {servers.data && list.length === 0 && (
        <div className="card">
          <EmptyState title={typeFilter ? "No devices of this type" : "No devices configured"}>
            {isAdmin && !typeFilter && (
              <button className="btn-primary mt-2" onClick={openNew}>
                <Plus className="size-4" /> Add your first device
              </button>
            )}
          </EmptyState>
        </div>
      )}
      {list.length > 0 && (
        <div className="card overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Name</th>
                <th>Type</th>
                <th>Address</th>
                <th>Groups</th>
                <th>Auth</th>
                <th>Sudo</th>
                <th>Enabled</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {list.map((s) => {
                const tr = tests[s.id];
                return (
                  <tr key={s.id}>
                    <td>
                      <Link to={`/servers/${s.id}`} className="font-medium text-blue-700 hover:underline dark:text-blue-300">
                        {s.name}
                      </Link>
                      {s.description && <div className="max-w-xs truncate text-xs text-zinc-500">{s.description}</div>}
                    </td>
                    <td className="text-xs">
                      <span className="inline-flex items-center gap-1">
                        {s.device_type === "switch" ? <Network className="size-3.5" /> : <ServerIcon className="size-3.5" />}
                        {s.device_type}
                        {s.snmp && <span className="rounded bg-zinc-100 px-1 text-[10px] dark:bg-zinc-800">SNMP v{s.snmp.version}</span>}
                      </span>
                    </td>
                    <td className="font-mono text-xs">
                      {s.device_type === "switch" && !s.username ? (
                        <>
                          {s.hostname}
                          {s.snmp && s.snmp.port !== 161 ? `:${s.snmp.port}/udp` : ""}
                        </>
                      ) : (
                        <>
                          {s.username}@{s.hostname}
                          {s.port !== 22 ? `:${s.port}` : ""}
                        </>
                      )}
                    </td>
                    <td className="text-xs">
                      {s.group_ids.length === 0 ? (
                        <span className="text-zinc-400">–</span>
                      ) : (
                        <div className="flex flex-wrap gap-1">
                          {s.group_ids.map((id) => (
                            <span key={id} className="rounded bg-zinc-100 px-1.5 py-0.5 dark:bg-zinc-800">
                              {groupName.get(id) ?? `#${id}`}
                            </span>
                          ))}
                        </div>
                      )}
                    </td>
                    <td className="text-xs">
                      {s.device_type === "switch" && !s.username ? (
                        <span>{snmpAuthLabel(s)}</span>
                      ) : s.auth_method === "key" ? (
                        <span className="inline-flex items-center gap-1">
                          <KeyRound className="size-3.5" /> {s.ssh_key_id != null ? keyName.get(s.ssh_key_id) ?? `key #${s.ssh_key_id}` : "–"}
                        </span>
                      ) : (
                        <span className="inline-flex items-center gap-1">
                          <Lock className="size-3.5" /> password{!s.has_password && <span className="text-red-600"> (missing)</span>}
                        </span>
                      )}
                    </td>
                    <td className="text-xs">{s.use_become ? "yes" : "no"}</td>
                    <td className="text-xs">
                      {s.enabled ? <span className="text-green-700 dark:text-green-400">enabled</span> : <span className="text-zinc-500">disabled</span>}
                    </td>
                    <td>
                      <div className="flex items-center justify-end gap-1">
                        {tr && tr !== "pending" && (
                          <span title={tr.message}>{tr.success ? <CheckCircle2 className="size-4 text-status-good" /> : <XCircle className="size-4 text-status-critical" />}</span>
                        )}
                        {isAdmin && (
                          <>
                            <button className="btn-ghost px-2" onClick={() => test(s)} disabled={tr === "pending"} title="Test connection">
                              {tr === "pending" ? <Loader2 className="size-4 animate-spin" /> : <Plug className="size-4" />}
                              <span className="hidden lg:inline">Test</span>
                            </button>
                            <button
                              className="btn-ghost px-2"
                              onClick={() => {
                                setEditing(s);
                                setFormOpen(true);
                              }}
                              title="Edit"
                            >
                              <Pencil className="size-4" />
                              <span className="hidden lg:inline">Edit</span>
                            </button>
                            <button className="btn-ghost px-2 text-red-600 dark:text-red-400" onClick={() => setDeleting(s)} title="Delete">
                              <Trash2 className="size-4" />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <ServerFormModal
        open={formOpen}
        server={editing}
        keys={keys.data ?? []}
        groups={groups.data ?? []}
        snmpDefaultSet={snmpDefaults.data ? snmpDefaults.data.community_set : null}
        onClose={() => setFormOpen(false)}
        onSaved={() => {
          setFormOpen(false);
          void servers.reload();
          void keys.reload();
          void groups.reload();
        }}
      />
      <div className="mt-6">
        <GroupsSection
          groups={groups.data ?? null}
          servers={servers.data ?? []}
          error={groups.error}
          onChanged={() => {
            void groups.reload();
            void servers.reload();
          }}
        />
      </div>
      <ConfirmDialog
        open={deleting !== null}
        title="Delete device"
        message={
          <>
            Delete <strong>{deleting?.name}</strong>? All collected results, task runs and logs for this device will be removed as well.
          </>
        }
        busy={busy}
        onConfirm={doDelete}
        onClose={() => setDeleting(null)}
      />
    </div>
  );
}
