import { useState, type FormEvent } from "react";
import { Copy, KeyRound, Plus, ScrollText, Trash2, UserRound, UserX, UserCheck } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Role, User, UserWithPassword } from "../api/types";
import { auditActionLabel, ROLE_DESCRIPTIONS, ROLE_LABELS, ROLES } from "../lib/auth";
import { copyText } from "../lib/clipboard";
import { formatDateTime, relativeTime } from "../lib/format";
import { useAsync } from "../lib/useAsync";
import { useAuth } from "./Auth";
import { ConfirmDialog, Modal } from "./Modal";
import { useToast } from "./Toast";
import { EmptyState, ErrorBox, Section, Spinner } from "./ui";

/** Shows a one-time password once (new user or reset). */
function OneTimePassword({ result, onClose }: { result: UserWithPassword | null; onClose: () => void }) {
  const toast = useToast();
  return (
    <Modal
      open={result !== null}
      onClose={onClose}
      title={`One-time password for ${result?.user.username ?? ""}`}
      size="sm"
      footer={
        <button className="btn-primary" onClick={onClose}>
          Done
        </button>
      }
    >
      {result && (
        <div className="space-y-3 text-sm">
          <p>Give this password to the user. It is shown only now and must be changed at the first login.</p>
          <div className="flex items-center gap-2">
            <code className="flex-1 rounded bg-zinc-100 px-3 py-2 font-mono text-base dark:bg-zinc-800" data-testid="one-time-password">
              {result.password}
            </code>
            <button
              className="btn-secondary"
              onClick={async () => {
                try {
                  await copyText(result.password);
                  toast.success("Copied");
                } catch (e) {
                  toast.error(errorMessage(e));
                }
              }}
              title="Copy"
            >
              <Copy className="size-4" />
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

function RoleSelect({ value, onChange, disabled, id }: { value: Role; onChange: (r: Role) => void; disabled?: boolean; id?: string }) {
  return (
    <select id={id} className="input w-auto py-1" value={value} onChange={(e) => onChange(e.target.value as Role)} disabled={disabled} aria-label="Role">
      {ROLES.map((r) => (
        <option key={r} value={r}>
          {ROLE_LABELS[r]}
        </option>
      ))}
    </select>
  );
}

function AddUserModal({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: (r: UserWithPassword) => void }) {
  const [username, setUsername] = useState("");
  const [role, setRole] = useState<Role>("viewer");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onCreated(await api.createUser(username.trim(), role));
      setUsername("");
      setRole("viewer");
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
      title="Add user"
      size="sm"
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" form="user-form" className="btn-primary" disabled={busy || !username.trim()}>
            {busy ? "Creating…" : "Create user"}
          </button>
        </>
      }
    >
      <form id="user-form" onSubmit={submit} className="space-y-3">
        <div>
          <label className="label" htmlFor="new-user-name">
            User name
          </label>
          <input id="new-user-name" className="input" value={username} onChange={(e) => setUsername(e.target.value)} autoFocus required />
          <p className="help">Letters, digits, ".", "_", "@", "-".</p>
        </div>
        <div>
          <label className="label" htmlFor="new-user-role">
            Role
          </label>
          <RoleSelect id="new-user-role" value={role} onChange={setRole} />
          <p className="help">
            {ROLE_LABELS[role]}: {ROLE_DESCRIPTIONS[role]}.
          </p>
        </div>
        <p className="help">A one-time password is generated; the user sets an own password at the first login.</p>
        {error && (
          <p role="alert" className="text-sm text-red-600 dark:text-red-400">
            {error}
          </p>
        )}
      </form>
    </Modal>
  );
}

/** Settings → Users (admin): accounts, roles, password resets. */
export function UsersSection() {
  const { me } = useAuth();
  const toast = useToast();
  const users = useAsync(() => api.listUsers(), []);
  const [adding, setAdding] = useState(false);
  const [shown, setShown] = useState<UserWithPassword | null>(null);
  const [deleting, setDeleting] = useState<User | null>(null);
  const [resetting, setResetting] = useState<User | null>(null);
  const [busy, setBusy] = useState(false);

  const act = async (fn: () => Promise<unknown>, ok: string) => {
    setBusy(true);
    try {
      await fn();
      toast.success(ok);
      void users.reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section
      title={
        <span className="inline-flex items-center gap-1.5">
          <UserRound className="size-4" /> Users
        </span>
      }
      actions={
        <button className="btn-primary" onClick={() => setAdding(true)}>
          <Plus className="size-4" /> Add user
        </button>
      }
    >
      <p className="help mb-3">
        {ROLES.map((r) => (
          <span key={r} className="mr-3 inline-block">
            <strong>{ROLE_LABELS[r]}</strong> {ROLE_DESCRIPTIONS[r]}
          </span>
        ))}
      </p>
      {users.loading && <Spinner />}
      {users.error && <ErrorBox error={users.error} onRetry={() => void users.reload()} />}
      {users.data && users.data.length === 0 && <EmptyState title="No users" />}
      {users.data && users.data.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>User</th>
                <th>Role</th>
                <th>State</th>
                <th>Last login</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {users.data.map((u) => {
                const self = u.id === me.id;
                return (
                  <tr key={u.id} className={u.disabled ? "text-zinc-500" : ""}>
                    <td className="font-medium">
                      {u.username}
                      {self && <span className="ml-1.5 text-xs font-normal text-zinc-500">(you)</span>}
                    </td>
                    <td>
                      <RoleSelect
                        value={u.role}
                        disabled={busy}
                        onChange={(role) => void act(() => api.updateUser(u.id, { role }), `${u.username} is now ${ROLE_LABELS[role]}`)}
                      />
                    </td>
                    <td className="text-xs">
                      {u.disabled ? "disabled" : u.must_change_password ? "must change password" : "active"}
                    </td>
                    <td className="whitespace-nowrap text-xs text-zinc-500" title={u.last_login_at ? formatDateTime(u.last_login_at) : undefined}>
                      {u.last_login_at ? relativeTime(u.last_login_at) : "never"}
                    </td>
                    <td>
                      <div className="flex items-center justify-end gap-1">
                        <button className="btn-ghost px-2" onClick={() => setResetting(u)} disabled={busy} title="Reset password">
                          <KeyRound className="size-4" />
                        </button>
                        {!self && (
                          <button
                            className="btn-ghost px-2"
                            disabled={busy}
                            onClick={() => void act(() => api.updateUser(u.id, { disabled: !u.disabled }), `${u.username} ${u.disabled ? "enabled" : "disabled"}`)}
                            title={u.disabled ? "Enable" : "Disable"}
                          >
                            {u.disabled ? <UserCheck className="size-4" /> : <UserX className="size-4" />}
                          </button>
                        )}
                        {!self && (
                          <button className="btn-ghost px-2 text-red-600 dark:text-red-400" onClick={() => setDeleting(u)} disabled={busy} title="Delete">
                            <Trash2 className="size-4" />
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <p className="help">Changing the role, disabling or resetting the password logs the user out. The last admin cannot be demoted, disabled or deleted.</p>
        </div>
      )}
      <AddUserModal
        open={adding}
        onClose={() => setAdding(false)}
        onCreated={(r) => {
          setAdding(false);
          setShown(r);
          void users.reload();
        }}
      />
      <OneTimePassword result={shown} onClose={() => setShown(null)} />
      <ConfirmDialog
        open={resetting !== null}
        title="Reset password"
        message={`${resetting?.username} gets a new one-time password and is logged out.`}
        confirmLabel="Reset password"
        busy={busy}
        onClose={() => setResetting(null)}
        onConfirm={async () => {
          if (!resetting) return;
          setBusy(true);
          try {
            setShown(await api.resetUserPassword(resetting.id));
            setResetting(null);
            void users.reload();
          } catch (e) {
            toast.error(errorMessage(e));
          } finally {
            setBusy(false);
          }
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        title="Delete user"
        message={`Delete ${deleting?.username}? Runs started by this user keep the name.`}
        busy={busy}
        onClose={() => setDeleting(null)}
        onConfirm={() =>
          void act(async () => {
            if (deleting) await api.deleteUser(deleting.id);
            setDeleting(null);
          }, `${deleting?.username} deleted`)
        }
      />
    </Section>
  );
}

/** Settings → Audit log (admin): logins, failed logins, user changes. */
export function AuditLogSection() {
  const [limit, setLimit] = useState(50);
  const log = useAsync(() => api.audit(limit), [limit]);
  return (
    <Section
      title={
        <span className="inline-flex items-center gap-1.5">
          <ScrollText className="size-4" /> Audit log
        </span>
      }
      actions={
        <button className="btn-secondary" onClick={() => void log.reload()} disabled={log.refreshing}>
          Refresh
        </button>
      }
    >
      {log.loading && <Spinner />}
      {log.error && <ErrorBox error={log.error} onRetry={() => void log.reload()} />}
      {log.data && log.data.length === 0 && <EmptyState title="No entries yet" />}
      {log.data && log.data.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Time</th>
                <th>User</th>
                <th>Action</th>
                <th>Address</th>
              </tr>
            </thead>
            <tbody>
              {log.data.map((e) => (
                <tr key={e.id} className={e.action === "login_failed" ? "text-red-700 dark:text-red-400" : ""}>
                  <td className="whitespace-nowrap text-xs">{formatDateTime(e.at)}</td>
                  <td className="text-xs">{e.username ?? (e.action === "login_failed" ? "–" : "system")}</td>
                  <td className="text-xs">
                    {auditActionLabel(e.action)} {e.detail && <span className="font-medium">{e.detail}</span>}
                  </td>
                  <td className="font-mono text-xs text-zinc-500">{e.ip ?? "–"}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {log.data.length >= limit && (
            <button className="btn-ghost mt-2 text-xs" onClick={() => setLimit((l) => l * 4)}>
              Show more
            </button>
          )}
        </div>
      )}
    </Section>
  );
}
