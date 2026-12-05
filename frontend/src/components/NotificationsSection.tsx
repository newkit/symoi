import { useState, type FormEvent } from "react";
import { Bell, Pencil, Plus, Send, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { ChannelKind, NotificationChannel } from "../api/types";
import { formatDateTime, relativeTime } from "../lib/format";
import {
  CHANNEL_FIELDS, CHANNEL_KINDS, KIND_LABELS, channelTarget, emptyForm, formFromChannel, formFromConfig, inputFromForm, missingFields,
  quietHoursLabel, quietHoursProblem, type ChannelForm, type FieldSpec,
} from "../lib/notifications";
import { useAsync } from "../lib/useAsync";
import { ConfirmDialog, Modal } from "./Modal";
import { useToast } from "./Toast";
import { EmptyState, ErrorBox, Section, Spinner, Toggle } from "./ui";

function ConfigField({ f, form, setForm, stored }: { f: FieldSpec; form: ChannelForm; setForm: (fn: (x: ChannelForm) => ChannelForm) => void; stored: boolean }) {
  const id = `ch-${f.key}`;
  const value = form.config[f.key] ?? "";
  const set = (v: string) => setForm((x) => ({ ...x, config: { ...x.config, [f.key]: v } }));
  const cleared = form.clear.has(f.key);
  return (
    <div>
      <label className="label" htmlFor={id}>
        {f.label}
        {f.required && " *"}
      </label>
      {f.type === "select" ? (
        <select id={id} className="input" value={value} onChange={(e) => set(e.target.value)}>
          {f.options?.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      ) : f.type === "list" ? (
        <textarea id={id} className="input" rows={2} value={value} placeholder={f.placeholder} onChange={(e) => set(e.target.value)} />
      ) : (
        <input
          id={id}
          className="input"
          type={f.type === "secret" ? "password" : f.type === "number" ? "number" : "text"}
          autoComplete={f.type === "secret" ? "new-password" : "off"}
          value={value}
          disabled={cleared}
          placeholder={f.type === "secret" && stored ? "stored – leave empty to keep" : f.placeholder}
          onChange={(e) => set(e.target.value)}
        />
      )}
      {f.type === "secret" && stored && !f.required && (
        <label className="mt-1 flex items-center gap-1.5 text-xs text-zinc-600 dark:text-zinc-400">
          <input
            type="checkbox"
            checked={cleared}
            onChange={(e) =>
              setForm((x) => {
                const clear = new Set(x.clear);
                if (e.target.checked) clear.add(f.key);
                else clear.delete(f.key);
                return { ...x, clear };
              })
            }
          />
          remove the stored {f.label.toLowerCase()}
        </label>
      )}
      {f.help && <p className="help">{f.help}</p>}
    </div>
  );
}

function ChannelModal({ open, channel, onClose, onSaved }: { open: boolean; channel: NotificationChannel | null; onClose: () => void; onSaved: () => void }) {
  const [form, setForm] = useState<ChannelForm>(() => (channel ? formFromChannel(channel) : emptyForm()));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const stored = channel && channel.kind === form.kind ? channel.secrets_set : [];
  const missing = missingFields(form.kind, form.config, stored);
  const quietProblem = quietHoursProblem(form.quiet_start, form.quiet_end);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const input = inputFromForm(form);
      if (channel) await api.updateNotificationChannel(channel.id, input);
      else await api.createNotificationChannel(input);
      onSaved();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={channel ? `Edit ${channel.name}` : "Add notification channel"}
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" form="channel-form" className="btn-primary" disabled={busy || !form.name.trim() || missing.length > 0 || quietProblem !== null}>
            {busy ? "Saving…" : "Save"}
          </button>
        </>
      }
    >
      <form id="channel-form" onSubmit={submit} className="space-y-4">
        <div className="grid gap-3 sm:grid-cols-2">
          <div>
            <label className="label" htmlFor="ch-name">
              Name *
            </label>
            <input id="ch-name" className="input" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} autoFocus required />
          </div>
          <div>
            <label className="label" htmlFor="ch-kind">
              Type
            </label>
            <select
              id="ch-kind"
              className="input"
              value={form.kind}
              onChange={(e) => {
                const kind = e.target.value as ChannelKind;
                setForm({ ...form, kind, config: formFromConfig(kind, channel?.kind === kind ? channel.config : {}), clear: new Set() });
              }}
            >
              {CHANNEL_KINDS.map((k) => (
                <option key={k} value={k}>
                  {KIND_LABELS[k]}
                </option>
              ))}
            </select>
          </div>
        </div>
        <fieldset className="grid gap-3 rounded-md border border-zinc-200 p-3 sm:grid-cols-2 dark:border-zinc-700">
          <legend className="px-1 text-xs font-medium text-zinc-500">{KIND_LABELS[form.kind]}</legend>
          {CHANNEL_FIELDS[form.kind].map((f) => (
            <div key={f.key} className={f.type === "list" || f.key === "url" || f.key === "topic" ? "sm:col-span-2" : ""}>
              <ConfigField f={f} form={form} setForm={setForm} stored={stored.includes(f.key)} />
            </div>
          ))}
        </fieldset>
        <div className="grid gap-3 sm:grid-cols-2">
          <div>
            <label className="label" htmlFor="ch-min">
              Notify about
            </label>
            <select id="ch-min" className="input" value={form.min_severity} onChange={(e) => setForm({ ...form, min_severity: e.target.value as ChannelForm["min_severity"] })}>
              <option value="warning">warnings and critical issues</option>
              <option value="critical">critical issues only</option>
            </select>
          </div>
          <div>
            <label className="label" htmlFor="ch-repeat">
              Remind every (minutes)
            </label>
            <input id="ch-repeat" className="input" type="number" min={5} max={10080} placeholder="never" value={form.repeat} onChange={(e) => setForm({ ...form, repeat: e.target.value })} />
            <p className="help">Repeats open issues; empty = once.</p>
          </div>
          <div>
            <label className="label" htmlFor="ch-quiet-start">
              Quiet hours from
            </label>
            <input id="ch-quiet-start" className="input" placeholder="22:00" value={form.quiet_start} onChange={(e) => setForm({ ...form, quiet_start: e.target.value })} />
          </div>
          <div>
            <label className="label" htmlFor="ch-quiet-end">
              to
            </label>
            <input id="ch-quiet-end" className="input" placeholder="07:00" value={form.quiet_end} onChange={(e) => setForm({ ...form, quiet_end: e.target.value })} />
          </div>
        </div>
        <p className="help -mt-2">Quiet hours (time of the Symoi server) hold messages back; changes are sent when they end.{quietProblem && <span className="ml-1 text-red-600 dark:text-red-400">{quietProblem}</span>}</p>
        <div className="space-y-2">
          <Toggle checked={form.notify_recovery} onChange={(v) => setForm({ ...form, notify_recovery: v })} label="Recovery messages" help="Tell when all issues of a server are resolved." />
          <Toggle checked={form.enabled} onChange={(v) => setForm({ ...form, enabled: v })} label="Enabled" />
        </div>
        {missing.length > 0 && <p className="help">Required: {missing.join(", ")}</p>}
        {error && (
          <p role="alert" className="text-sm text-red-600 dark:text-red-400">
            {error}
          </p>
        )}
      </form>
    </Modal>
  );
}

/** Settings → Notifications (admin): channels and the delivery log. */
export function NotificationsSection() {
  const toast = useToast();
  const channels = useAsync(() => api.notificationChannels(), []);
  const log = useAsync(() => api.notificationLog(50), [], { refreshMs: 30_000, keepPrevious: true });
  const [editing, setEditing] = useState<NotificationChannel | "new" | null>(null);
  const [deleting, setDeleting] = useState<NotificationChannel | null>(null);
  const [busy, setBusy] = useState<number | null>(null);

  const reload = () => {
    void channels.reload();
    void log.reload();
  };

  const test = async (ch: NotificationChannel) => {
    setBusy(ch.id);
    try {
      const r = await api.testNotificationChannel(ch.id);
      if (r.ok) toast.success(`Test message sent via ${ch.name}`);
      else toast.error(`${ch.name}: ${r.error ?? "failed"}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
      void log.reload();
    }
  };

  return (
    <Section
      title={
        <span className="inline-flex items-center gap-1.5">
          <Bell className="size-4" /> Notifications
        </span>
      }
      actions={
        <button className="btn-primary" onClick={() => setEditing("new")}>
          <Plus className="size-4" /> Add channel
        </button>
      }
    >
      <p className="help mb-3">
        Symoi sends a message when a server gets a new issue and when its issues are resolved. Muted issues are not sent; an issue has to last a minute
        before it is sent.
      </p>
      {channels.loading && <Spinner />}
      {channels.error && <ErrorBox error={channels.error} onRetry={() => void channels.reload()} />}
      {channels.data && channels.data.length === 0 && (
        <EmptyState title="No notification channels">Add an email address, an ntfy topic, a Gotify server or a webhook.</EmptyState>
      )}
      {channels.data && channels.data.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Name</th>
                <th>Type</th>
                <th>Target</th>
                <th>Rules</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {channels.data.map((ch) => (
                <tr key={ch.id} className={ch.enabled ? "" : "text-zinc-500"}>
                  <td className="font-medium">
                    {ch.name}
                    {!ch.enabled && <span className="ml-1.5 text-xs font-normal">(disabled)</span>}
                  </td>
                  <td className="text-xs">{KIND_LABELS[ch.kind]}</td>
                  <td className="max-w-xs truncate text-xs" title={channelTarget(ch)}>
                    {channelTarget(ch)}
                  </td>
                  <td className="text-xs">
                    {ch.min_severity === "critical" ? "critical only" : "warnings + critical"}
                    {ch.notify_recovery && " · recovery"}
                    {ch.repeat_minutes && ` · every ${ch.repeat_minutes} min`}
                    {quietHoursLabel(ch) && ` · quiet ${quietHoursLabel(ch)}`}
                  </td>
                  <td>
                    <div className="flex items-center justify-end gap-1">
                      <button className="btn-ghost px-2" onClick={() => void test(ch)} disabled={busy !== null} title="Send a test message">
                        <Send className="size-4" />
                      </button>
                      <button className="btn-ghost px-2" onClick={() => setEditing(ch)} title="Edit">
                        <Pencil className="size-4" />
                      </button>
                      <button className="btn-ghost px-2 text-red-600 dark:text-red-400" onClick={() => setDeleting(ch)} title="Delete">
                        <Trash2 className="size-4" />
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="help">Saving a channel sends the currently open issues once more under the new settings.</p>
        </div>
      )}

      <h3 className="mt-6 mb-2 text-sm font-semibold">Delivery log</h3>
      {log.error && <ErrorBox error={log.error} />}
      {log.data && log.data.length === 0 && <p className="help">Nothing sent yet.</p>}
      {log.data && log.data.length > 0 && (
        <div className="max-h-80 overflow-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>When</th>
                <th>Channel</th>
                <th>Server</th>
                <th>Message</th>
                <th>Result</th>
              </tr>
            </thead>
            <tbody>
              {log.data.map((e) => (
                <tr key={e.id}>
                  <td className="whitespace-nowrap text-xs text-zinc-500" title={formatDateTime(e.at)}>
                    {relativeTime(e.at)}
                  </td>
                  <td className="text-xs">{e.channel_name}</td>
                  <td className="text-xs">{e.server_name ?? "–"}</td>
                  <td className="text-xs">
                    <span className="mr-1.5 text-zinc-500">{e.event}</span>
                    {e.title}
                  </td>
                  <td className="text-xs">
                    {e.ok ? <span className="text-green-700 dark:text-green-400">sent</span> : <span className="text-red-600 dark:text-red-400" title={e.error ?? undefined}>failed: {e.error}</span>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {editing !== null && (
        <ChannelModal
          open
          channel={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            toast.success("Channel saved");
            setEditing(null);
            reload();
          }}
        />
      )}
      <ConfirmDialog
        open={deleting !== null}
        title="Delete notification channel"
        message={`Delete ${deleting?.name}? Its log entries are kept.`}
        onConfirm={async () => {
          if (!deleting) return;
          try {
            await api.deleteNotificationChannel(deleting.id);
            toast.success(`${deleting.name} deleted`);
            reload();
          } catch (e) {
            toast.error(errorMessage(e));
          } finally {
            setDeleting(null);
          }
        }}
        onClose={() => setDeleting(null)}
      />
    </Section>
  );
}
