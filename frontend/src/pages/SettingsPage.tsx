import { useEffect, useState, type FormEvent } from "react";
import { Check, Copy, KeyRound, Plus, Save, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Settings, SshKey, VulnMinSeverity } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { formatDateTime, formatDuration } from "../lib/format";
import { ConfirmDialog, Modal } from "../components/Modal";
import { useToast } from "../components/Toast";
import { EmptyState, ErrorBox, PageHeader, Section, Spinner, Toggle } from "../components/ui";
import { VULN_MIN_OPTIONS } from "../lib/vulns";
import { copyText } from "../lib/clipboard";
import { LlmSettingsSection } from "../components/LlmSettingsSection";
import { SnmpSettingsSection } from "../components/SnmpSettingsSection";
import { ConfigTransferSection } from "../components/ConfigTransferSection";
import { AuditLogSection, UsersSection } from "../components/UsersSection";
import { NotificationsSection } from "../components/NotificationsSection";
import { useCan } from "../components/Auth";
import { UNIT_SECONDS, splitDuration, type DurationUnit } from "../lib/mute";

function CopyButton({ text, label = "Copy public key" }: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  const toast = useToast();
  return (
    <button
      type="button"
      className="btn-ghost px-2"
      title={label}
      onClick={async () => {
        try {
          await copyText(text);
          setDone(true);
          window.setTimeout(() => setDone(false), 1500);
        } catch (e) {
          toast.error(`Copy failed: ${errorMessage(e)}`);
        }
      }}
    >
      {done ? <Check className="size-4 text-status-good" /> : <Copy className="size-4" />}
      <span className="hidden lg:inline">{done ? "Copied" : "Copy"}</span>
    </button>
  );
}

// ---------------- SSH keys ----------------

function AddKeyModal({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: (k: SshKey) => void }) {
  const [mode, setMode] = useState<"generate" | "import">("generate");
  const [name, setName] = useState("");
  const [keyType, setKeyType] = useState<"ed25519" | "rsa">("ed25519");
  const [comment, setComment] = useState("");
  const [priv, setPriv] = useState("");
  const [pub, setPub] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setName("");
      setComment("");
      setPriv("");
      setPub("");
      setError(null);
    }
  }, [open]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Name is required");
    if (mode === "import" && !priv.trim()) return setError("Paste the private key");
    setSaving(true);
    setError(null);
    try {
      const k =
        mode === "generate"
          ? await api.generateSshKey({ name: name.trim(), key_type: keyType, comment: comment.trim() || null })
          : await api.importSshKey({ name: name.trim(), private_key: priv.endsWith("\n") ? priv : priv + "\n", public_key: pub.trim() || null });
      onCreated(k);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title="Add SSH key"
      size="lg"
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={onClose} disabled={saving}>
            Cancel
          </button>
          <button type="submit" form="key-form" className="btn-primary" disabled={saving}>
            {saving ? "Working…" : mode === "generate" ? "Generate key" : "Import key"}
          </button>
        </>
      }
    >
      <form id="key-form" onSubmit={submit} className="space-y-4">
        <div className="inline-flex rounded-md border border-zinc-300 p-0.5 dark:border-zinc-700" role="group">
          {(["generate", "import"] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMode(m)}
              aria-pressed={mode === m}
              className={`rounded px-3 py-1 text-sm font-medium ${mode === m ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900" : "text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"}`}
            >
              {m === "generate" ? "Generate new key" : "Import existing key"}
            </button>
          ))}
        </div>
        {error && <ErrorBox error={error} />}
        <div>
          <label className="label" htmlFor="k-name">
            Name
          </label>
          <input id="k-name" className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="symoi-monitoring" autoFocus />
        </div>
        {mode === "generate" ? (
          <div className="grid gap-4 sm:grid-cols-2">
            <div>
              <label className="label" htmlFor="k-type">
                Key type
              </label>
              <select id="k-type" className="input" value={keyType} onChange={(e) => setKeyType(e.target.value as "ed25519" | "rsa")}>
                <option value="ed25519">ed25519 (recommended)</option>
                <option value="rsa">RSA</option>
              </select>
            </div>
            <div>
              <label className="label" htmlFor="k-comment">
                Comment <span className="font-normal text-zinc-500">(optional)</span>
              </label>
              <input id="k-comment" className="input" value={comment} onChange={(e) => setComment(e.target.value)} placeholder="symoi@monitoring" />
            </div>
            <p className="help sm:col-span-2">After generating, copy the public key into ~/.ssh/authorized_keys on each server.</p>
          </div>
        ) : (
          <>
            <div>
              <label className="label" htmlFor="k-priv">
                Private key
              </label>
              <textarea
                id="k-priv"
                className="input font-mono text-xs"
                rows={8}
                value={priv}
                onChange={(e) => setPriv(e.target.value)}
                placeholder={"-----BEGIN OPENSSH PRIVATE KEY-----\n…\n-----END OPENSSH PRIVATE KEY-----"}
                spellCheck={false}
                autoComplete="off"
              />
              <p className="help">Stored on the Symoi server and never returned by the API. Passphrase-protected keys are not supported.</p>
            </div>
            <div>
              <label className="label" htmlFor="k-pub">
                Public key <span className="font-normal text-zinc-500">(optional – derived if omitted)</span>
              </label>
              <textarea id="k-pub" className="input font-mono text-xs" rows={2} value={pub} onChange={(e) => setPub(e.target.value)} placeholder="ssh-ed25519 AAAA… comment" spellCheck={false} />
            </div>
          </>
        )}
        <button type="submit" className="hidden" />
      </form>
    </Modal>
  );
}

function SshKeysSection() {
  const keys = useAsync(() => api.listSshKeys(), []);
  const toast = useToast();
  const [adding, setAdding] = useState(false);
  const [created, setCreated] = useState<SshKey | null>(null);
  const [deleting, setDeleting] = useState<SshKey | null>(null);
  const [busy, setBusy] = useState(false);

  const doDelete = async () => {
    if (!deleting) return;
    setBusy(true);
    try {
      await api.deleteSshKey(deleting.id);
      toast.success(`Key "${deleting.name}" deleted`);
      setDeleting(null);
      void keys.reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section
      title="SSH keys"
      actions={
        <button className="btn-primary" onClick={() => setAdding(true)}>
          <Plus className="size-4" /> Add key
        </button>
      }
    >
      {keys.loading && <Spinner />}
      {keys.error && <ErrorBox error={keys.error} onRetry={() => void keys.reload()} />}
      {keys.data && keys.data.length === 0 && (
        <EmptyState title="No SSH keys" icon={<KeyRound className="size-8 text-zinc-300 dark:text-zinc-600" />}>
          Generate a key pair or import an existing private key to authenticate against your servers.
        </EmptyState>
      )}
      {keys.data && keys.data.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Name</th>
                <th>Type</th>
                <th>Fingerprint</th>
                <th className="text-right">Used by</th>
                <th>Created</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {keys.data.map((k) => (
                <tr key={k.id}>
                  <td className="font-medium">{k.name}</td>
                  <td className="text-xs">{k.key_type}</td>
                  <td className="max-w-[16rem] truncate font-mono text-xs" title={k.fingerprint}>
                    {k.fingerprint}
                  </td>
                  <td className="tabular text-right">
                    {k.used_by} server{k.used_by === 1 ? "" : "s"}
                  </td>
                  <td className="whitespace-nowrap text-xs text-zinc-500">{formatDateTime(k.created_at)}</td>
                  <td>
                    <div className="flex items-center justify-end gap-1">
                      <CopyButton text={k.public_key} />
                      <button
                        className="btn-ghost px-2 text-red-600 dark:text-red-400"
                        onClick={() => setDeleting(k)}
                        disabled={k.used_by > 0}
                        title={k.used_by > 0 ? `In use by ${k.used_by} server(s) – reassign them before deleting` : "Delete"}
                      >
                        <Trash2 className="size-4" />
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {keys.data.some((k) => k.used_by > 0) && <p className="help">Keys that are in use by servers cannot be deleted.</p>}
        </div>
      )}
      <AddKeyModal
        open={adding}
        onClose={() => setAdding(false)}
        onCreated={(k) => {
          setAdding(false);
          setCreated(k);
          toast.success(`Key "${k.name}" added`);
          void keys.reload();
        }}
      />
      <Modal open={created !== null} onClose={() => setCreated(null)} title={`Key "${created?.name}" ready`} footer={<button className="btn-primary" onClick={() => setCreated(null)}>Done</button>}>
        {created && (
          <div className="space-y-3 text-sm">
            <p>Add this public key to <code className="font-mono">~/.ssh/authorized_keys</code> of the monitoring user on each server:</p>
            <pre className="max-h-48 overflow-auto rounded-md bg-zinc-100 p-2 font-mono text-xs break-all whitespace-pre-wrap dark:bg-zinc-950">{created.public_key}</pre>
            <div className="flex items-center justify-between">
              <span className="font-mono text-xs text-zinc-500">{created.fingerprint}</span>
              <CopyButton text={created.public_key} />
            </div>
          </div>
        )}
      </Modal>
      <ConfirmDialog
        open={deleting !== null}
        title="Delete SSH key"
        message={
          <>
            Delete key <strong>{deleting?.name}</strong>? The private key will be removed permanently.
          </>
        }
        busy={busy}
        onConfirm={doDelete}
        onClose={() => setDeleting(null)}
      />
    </Section>
  );
}

// ---------------- General settings ----------------

type NumericKey = Exclude<keyof Settings, "mute_durations_seconds" | "timezone" | "vuln_min_severity" | "vuln_only_fixable">;
const NON_NUMERIC = ["mute_durations_seconds", "timezone", "vuln_min_severity", "vuln_only_fixable"];
type SettingsForm = Record<NumericKey, string>;

/** IANA time zones offered for the timestamp display. */
const TZ_OPTIONS: string[] =
  typeof Intl !== "undefined" && "supportedValuesOf" in Intl
    ? (Intl as unknown as { supportedValuesOf: (k: string) => string[] }).supportedValuesOf("timeZone")
    : ["UTC", "Europe/Berlin", "Europe/London", "Europe/Moscow", "America/New_York", "America/Los_Angeles", "Asia/Tokyo", "Asia/Shanghai", "Australia/Sydney"];

const SCHEDULE_FIELDS: { key: NumericKey; label: string; unit: string; help: string; integer: true; min: number; duration?: boolean }[] = [
  { key: "default_interval_seconds", label: "Default job run rate", unit: "s", help: "Used by periodic tasks without their own interval.", integer: true, min: 30, duration: true },
  { key: "stale_after_seconds", label: "Stale threshold", unit: "s", help: "No successful contact for this long marks a server red.", integer: true, min: 60, duration: true },
  { key: "retention_days", label: "Retention", unit: "days", help: "Results and logs older than this are deleted.", integer: true, min: 1 },
  { key: "mac_retention_days", label: "MAC history retention", unit: "days", help: "MAC addresses not seen for this long leave the MAC trace (1–3650).", integer: true, min: 1 },
];

const THRESHOLD_ROWS: { label: string; warn: NumericKey; crit: NumericKey; unit: string; help: string }[] = [
  { label: "CPU load per core", warn: "cpu_load_warn", crit: "cpu_load_crit", unit: "", help: "5-minute load average divided by CPU count" },
  { label: "Memory used", warn: "memory_warn", crit: "memory_crit", unit: "%", help: "" },
  { label: "Disk used", warn: "disk_warn", crit: "disk_crit", unit: "%", help: "Per filesystem" },
  { label: "IO pressure", warn: "io_pressure_warn", crit: "io_pressure_crit", unit: "%", help: "PSI \"some\" avg60, or iowait % without PSI" },
  { label: "Disk IO load", warn: "disk_io_warn", crit: "disk_io_crit", unit: "%", help: "Busy time per disk" },
  { label: "Network load", warn: "net_util_warn", crit: "net_util_crit", unit: "%", help: "Share of the link speed (if reported)" },
];

function toForm(s: Settings): SettingsForm {
  return Object.fromEntries(
    Object.entries(s)
      .filter(([k]) => !NON_NUMERIC.includes(k))
      .map(([k, v]) => [k, String(v)]),
  ) as SettingsForm;
}

// ---- mute durations editor ----
interface DurationRow {
  key: number;
  indefinite: boolean;
  value: string;
  unit: DurationUnit;
}
const MAX_MUTE_DURATIONS = 10;
const MAX_MUTE_SECONDS = 10 * 365 * 86400;
let rowKey = 0;

function toRows(durations: number[]): DurationRow[] {
  return durations.map((d) => {
    const { value, unit } = splitDuration(d);
    return { key: rowKey++, indefinite: d === 0, value: d === 0 ? "1" : String(value), unit };
  });
}

/** Rows → seconds, or an error message. */
function rowsToSeconds(rows: DurationRow[]): number[] | string {
  if (rows.length === 0) return "Add at least one mute duration";
  const out: number[] = [];
  for (const r of rows) {
    if (r.indefinite) {
      out.push(0);
      continue;
    }
    const n = Number(r.value);
    if (r.value.trim() === "" || !Number.isInteger(n) || n < 1) return "Mute durations must be whole numbers ≥ 1";
    const secs = n * UNIT_SECONDS[r.unit];
    if (secs > MAX_MUTE_SECONDS) return "Mute durations must not exceed 10 years";
    out.push(secs);
  }
  if (new Set(out).size !== out.length) return "Mute durations must be unique";
  return out;
}

function MuteDurationsEditor({ rows, onChange }: { rows: DurationRow[]; onChange: (rows: DurationRow[]) => void }) {
  const update = (key: number, patch: Partial<DurationRow>) => onChange(rows.map((r) => (r.key === key ? { ...r, ...patch } : r)));
  return (
    <div>
      <h3 className="mb-1 text-sm font-semibold">Alarm mute durations</h3>
      <p className="help mb-2 mt-0">Options offered when muting an alarm on a server, in this order.</p>
      <ul className="space-y-2">
        {rows.map((r, idx) => (
          <li key={r.key} className="flex flex-wrap items-center gap-2">
            <select
              className="input w-40"
              value={r.indefinite ? "indefinite" : "duration"}
              onChange={(e) => update(r.key, { indefinite: e.target.value === "indefinite" })}
              aria-label={`Mute option ${idx + 1} type`}
            >
              <option value="duration">For a duration</option>
              <option value="indefinite">Indefinitely</option>
            </select>
            {!r.indefinite && (
              <>
                <input
                  className="input w-24"
                  type="number"
                  min={1}
                  step={1}
                  value={r.value}
                  onChange={(e) => update(r.key, { value: e.target.value })}
                  aria-label={`Mute option ${idx + 1} amount`}
                />
                <select className="input w-32" value={r.unit} onChange={(e) => update(r.key, { unit: e.target.value as DurationUnit })} aria-label={`Mute option ${idx + 1} unit`}>
                  {(Object.keys(UNIT_SECONDS) as DurationUnit[]).map((u) => (
                    <option key={u} value={u}>
                      {u}
                    </option>
                  ))}
                </select>
              </>
            )}
            <button
              type="button"
              className="btn-ghost p-1.5"
              onClick={() => onChange(rows.filter((x) => x.key !== r.key))}
              disabled={rows.length <= 1}
              aria-label={`Remove mute option ${idx + 1}`}
              title={rows.length <= 1 ? "At least one option is required" : "Remove"}
            >
              <Trash2 className="size-4" />
            </button>
          </li>
        ))}
      </ul>
      <button
        type="button"
        className="btn-ghost mt-2"
        onClick={() => onChange([...rows, { key: rowKey++, indefinite: false, value: "1", unit: "hours" }])}
        disabled={rows.length >= MAX_MUTE_DURATIONS}
      >
        <Plus className="size-4" /> Add option
      </button>
    </div>
  );
}

function VulnFilterEditor({ min, fixable, onChange }: { min: VulnMinSeverity; fixable: boolean; onChange: (m: VulnMinSeverity, f: boolean) => void }) {
  return (
    <div>
      <h3 className="mb-1 text-sm font-semibold">Vulnerability filter</h3>
      <p className="help mb-2">
        Which known vulnerabilities (task "Vulnerabilities") raise an issue and are listed by default. Critical / high ones with an available fix make
        a server red, the others yellow. A task can override this.
      </p>
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2 text-sm">
          Minimum severity
          <select className="input w-auto" value={min} onChange={(e) => onChange(e.target.value as VulnMinSeverity, fixable)} aria-label="Minimum severity">
            {VULN_MIN_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
        <Toggle checked={fixable} onChange={(v) => onChange(min, v)} label="Only with an available fix" />
      </div>
    </div>
  );
}

function GeneralSettingsSection() {
  const isAdmin = useCan("admin"); // others see the settings read-only
  const res = useAsync(() => api.getSettings(), []);
  const toast = useToast();
  const [form, setForm] = useState<SettingsForm | null>(null);
  const [tz, setTz] = useState("");
  const [vuln, setVuln] = useState<{ min: VulnMinSeverity; fixable: boolean }>({ min: "high", fixable: true });
  const [muteRows, setMuteRows] = useState<DurationRow[]>([]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (res.data) {
      setForm(toForm(res.data));
      setTz(res.data.timezone);
      setVuln({ min: res.data.vuln_min_severity, fixable: res.data.vuln_only_fixable });
      setMuteRows(toRows(res.data.mute_durations_seconds));
    }
  }, [res.data]);

  const set = (k: NumericKey, v: string) => setForm((f) => (f ? { ...f, [k]: v } : f));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!form || !res.data) return;
    const durations = rowsToSeconds(muteRows);
    if (typeof durations === "string") return setError(durations);
    const out = { mute_durations_seconds: durations, timezone: tz, vuln_min_severity: vuln.min, vuln_only_fixable: vuln.fixable } as Settings;
    for (const k of Object.keys(form) as NumericKey[]) {
      const n = Number(form[k]);
      if (form[k].trim() === "" || !Number.isFinite(n) || n < 0) return setError(`Invalid value for ${k}`);
      out[k] = n;
    }
    for (const f of SCHEDULE_FIELDS) {
      if (!Number.isInteger(out[f.key]) || out[f.key] < f.min) return setError(`${f.label} must be a whole number ≥ ${f.min}`);
    }
    for (const r of THRESHOLD_ROWS) {
      if (out[r.warn] > out[r.crit]) return setError(`${r.label}: warning threshold must not exceed critical threshold`);
    }
    setSaving(true);
    setError(null);
    try {
      const saved = await api.putSettings(out);
      res.setData(saved);
      toast.success("Settings saved");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const currentDurations = rowsToSeconds(muteRows);
  const dirty =
    !!form &&
    !!res.data &&
    (JSON.stringify(form) !== JSON.stringify(toForm(res.data)) ||
      tz !== res.data.timezone ||
      vuln.min !== res.data.vuln_min_severity ||
      vuln.fixable !== res.data.vuln_only_fixable ||
      JSON.stringify(currentDurations) !== JSON.stringify(res.data.mute_durations_seconds));

  return (
    <Section title="General settings">
      {res.loading && <Spinner />}
      {res.error && !form && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
      {form && (
        <form onSubmit={submit}><fieldset disabled={!isAdmin} className="space-y-6">
          {error && <ErrorBox error={error} />}
          <div className="grid gap-4 md:grid-cols-3">
            {SCHEDULE_FIELDS.map((f) => {
              const n = Number(form[f.key]);
              return (
                <div key={f.key}>
                  <label className="label" htmlFor={`set-${f.key}`}>
                    {f.label}
                  </label>
                  <div className="flex items-center gap-2">
                    <input id={`set-${f.key}`} className="input" type="number" min={f.min} step={1} value={form[f.key]} onChange={(e) => set(f.key, e.target.value)} />
                    <span className="text-sm text-zinc-500">{f.unit}</span>
                  </div>
                  <p className="help">
                    {f.help}
                    {f.duration && Number.isFinite(n) && n > 0 ? ` (${formatDuration(n)})` : ""}
                  </p>
                </div>
              );
            })}
            <div>
              <label className="label" htmlFor="set-timezone">
                Timestamp time zone
              </label>
              <select id="set-timezone" className="input" value={tz} onChange={(e) => setTz(e.target.value)}>
                <option value="">Browser default (local)</option>
                {TZ_OPTIONS.map((z) => (
                  <option key={z} value={z}>
                    {z}
                  </option>
                ))}
              </select>
              <p className="help">Time zone of the live capture timestamps (Network Analysis). Browser default follows the viewing browser.</p>
            </div>
          </div>
          <div>
            <h3 className="mb-2 text-sm font-semibold">Status thresholds</h3>
            <div className="overflow-x-auto">
              <table className="table-base">
                <thead>
                  <tr>
                    <th>Metric</th>
                    <th>
                      <span className="inline-flex items-center gap-1.5">
                        <span className="size-2.5 rounded-full bg-status-warning" /> Warning (yellow)
                      </span>
                    </th>
                    <th>
                      <span className="inline-flex items-center gap-1.5">
                        <span className="size-2.5 rounded-full bg-status-critical" /> Critical (red)
                      </span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {THRESHOLD_ROWS.map((r) => (
                    <tr key={r.label}>
                      <td>
                        <div className="font-medium">{r.label}</div>
                        {r.help && <div className="text-xs text-zinc-500">{r.help}</div>}
                      </td>
                      {[r.warn, r.crit].map((k) => (
                        <td key={k}>
                          <div className="flex items-center gap-1.5">
                            <input className="input w-28" type="number" min={0} step="any" value={form[k]} onChange={(e) => set(k, e.target.value)} aria-label={`${r.label} ${k.endsWith("warn") ? "warning" : "critical"}`} />
                            <span className="text-sm text-zinc-500">{r.unit}</span>
                          </div>
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
          <MuteDurationsEditor rows={muteRows} onChange={setMuteRows} />
          <VulnFilterEditor min={vuln.min} fixable={vuln.fixable} onChange={(min, fixable) => setVuln({ min, fixable })} />
          <div className="flex items-center gap-2">
            {isAdmin ? (
              <button type="submit" className="btn-primary" disabled={saving || !dirty}>
                <Save className="size-4" /> {saving ? "Saving…" : "Save settings"}
              </button>
            ) : (
              <span className="help">Only admins change the settings.</span>
            )}
            {dirty && (
              <button
                type="button"
                className="btn-ghost"
                onClick={() => {
                  if (!res.data) return;
                  setForm(toForm(res.data));
                  setMuteRows(toRows(res.data.mute_durations_seconds));
                  setVuln({ min: res.data.vuln_min_severity, fixable: res.data.vuln_only_fixable });
                }}
              >
                Reset
              </button>
            )}
          </div>
        </fieldset></form>
      )}
    </Section>
  );
}

export function SettingsPage() {
  const isAdmin = useCan("admin");
  return (
    <div className="space-y-6">
      <PageHeader title="Settings" subtitle="SSH credentials, scheduling, status thresholds, notifications, SNMP, the LLM, users and configuration backup" />
      {isAdmin && <SshKeysSection />}
      <GeneralSettingsSection />
      {isAdmin && (
        <>
          <NotificationsSection />
          <SnmpSettingsSection />
          <LlmSettingsSection />
          <UsersSection />
          <AuditLogSection />
          <ConfigTransferSection />
        </>
      )}
    </div>
  );
}
