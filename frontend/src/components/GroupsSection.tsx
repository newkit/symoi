import { useEffect, useState, type FormEvent } from "react";
import { Boxes, Pencil, Plus, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { Group, GroupInput, Server } from "../api/types";
import { ConfirmDialog, Modal } from "./Modal";
import { RunTasksMenu } from "./RunTasksMenu";
import { useAuth } from "./Auth";
import { useToast } from "./Toast";
import { EmptyState, ErrorBox, Section } from "./ui";

function GroupFormModal({ open, group, servers, onClose, onSaved }: { open: boolean; group: Group | null; servers: Server[]; onClose: () => void; onSaved: () => void }) {
  const toast = useToast();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [members, setMembers] = useState<number[]>([]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setName(group?.name ?? "");
    setDescription(group?.description ?? "");
    setMembers(group?.server_ids ?? []);
    setError(null);
  }, [open, group]);

  const toggle = (id: number) => setMembers((m) => (m.includes(id) ? m.filter((x) => x !== id) : [...m, id]));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Name is required");
    const body: GroupInput = { name: name.trim(), description, server_ids: members };
    setSaving(true);
    setError(null);
    try {
      if (group) await api.updateGroup(group.id, body);
      else await api.createGroup(body);
      toast.success(group ? `Group "${body.name}" updated` : `Group "${body.name}" created`);
      onSaved();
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
      title={group ? `Edit group ${group.name}` : "Add server group"}
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={onClose} disabled={saving}>
            Cancel
          </button>
          <button type="submit" form="group-form" className="btn-primary" disabled={saving}>
            {saving ? "Saving…" : group ? "Save" : "Create group"}
          </button>
        </>
      }
    >
      <form id="group-form" onSubmit={submit} className="space-y-4">
        {error && <ErrorBox error={error} />}
        <div>
          <label className="label" htmlFor="g-name">
            Name
          </label>
          <input id="g-name" className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. databases, production, web" required />
        </div>
        <div>
          <label className="label" htmlFor="g-desc">
            Description
          </label>
          <input id="g-desc" className="input" value={description} onChange={(e) => setDescription(e.target.value)} />
        </div>
        <fieldset>
          <legend className="label">Members ({members.length})</legend>
          {servers.length === 0 ? (
            <div className="text-sm text-zinc-500">No servers configured yet.</div>
          ) : (
            <div className="grid max-h-60 gap-1 overflow-auto rounded-md border border-zinc-200 p-2 sm:grid-cols-2 dark:border-zinc-800">
              {servers.map((s) => (
                <label key={s.id} className="flex cursor-pointer items-center gap-2 rounded px-1.5 py-1 text-sm hover:bg-zinc-50 dark:hover:bg-zinc-800/60">
                  <input type="checkbox" className="size-4 accent-blue-600" checked={members.includes(s.id)} onChange={() => toggle(s.id)} />
                  <span className="truncate">{s.name}</span>
                  <span className="truncate text-xs text-zinc-500">{s.hostname}</span>
                </label>
              ))}
            </div>
          )}
        </fieldset>
        <button type="submit" className="hidden" />
      </form>
    </Modal>
  );
}

/** Server groups: list, create/edit/delete, run tasks on a whole group. */
export function GroupsSection({ groups, servers, error, onChanged }: { groups: Group[] | null; servers: Server[]; error: string | null; onChanged: () => void }) {
  const toast = useToast();
  const [editing, setEditing] = useState<Group | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [deleting, setDeleting] = useState<Group | null>(null);
  const [busy, setBusy] = useState(false);
  const name = (id: number) => servers.find((s) => s.id === id)?.name ?? `#${id}`;
  const { can } = useAuth();
  const isAdmin = can("admin");

  const doDelete = async () => {
    if (!deleting) return;
    setBusy(true);
    try {
      await api.deleteGroup(deleting.id);
      toast.success(`Group "${deleting.name}" deleted`);
      setDeleting(null);
      onChanged();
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
          <Boxes className="size-4" /> Server groups
        </span>
      }
      actions={
        isAdmin && (
          <button
            className="btn-secondary"
            onClick={() => {
              setEditing(null);
              setFormOpen(true);
            }}
          >
            <Plus className="size-4" /> Add group
          </button>
        )
      }
    >
      {error && <ErrorBox error={error} />}
      {groups && groups.length === 0 && (
        <EmptyState title="No server groups">Group servers (e.g. by role or environment) to target tasks at them and run tasks on a whole group.</EmptyState>
      )}
      {groups && groups.length > 0 && (
        <div className="overflow-x-auto">
          <table className="table-base">
            <thead>
              <tr>
                <th>Group</th>
                <th>Members</th>
                <th className="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {groups.map((g) => (
                <tr key={g.id}>
                  <td>
                    <div className="font-medium">{g.name}</div>
                    {g.description && <div className="max-w-xs truncate text-xs text-zinc-500">{g.description}</div>}
                  </td>
                  <td className="max-w-md text-xs">
                    {g.server_ids.length === 0 ? (
                      <span className="text-zinc-500">no servers</span>
                    ) : (
                      <div className="flex flex-wrap gap-1">
                        {g.server_ids.map((id) => (
                          <span key={id} className="rounded bg-zinc-100 px-1.5 py-0.5 dark:bg-zinc-800">
                            {name(id)}
                          </span>
                        ))}
                      </div>
                    )}
                  </td>
                  <td>
                    <div className="flex items-center justify-end gap-1">
                      {can("operator") && <RunTasksMenu target={{ type: "group", group: g, servers }} compact />}
                      {isAdmin && (
                        <>
                          <button
                            className="btn-ghost px-2"
                            onClick={() => {
                              setEditing(g);
                              setFormOpen(true);
                            }}
                            title="Edit"
                          >
                            <Pencil className="size-4" />
                          </button>
                          <button className="btn-ghost px-2 text-red-600 dark:text-red-400" onClick={() => setDeleting(g)} title="Delete">
                            <Trash2 className="size-4" />
                          </button>
                        </>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <GroupFormModal
        open={formOpen}
        group={editing}
        servers={[...servers].sort((a, b) => a.name.localeCompare(b.name))}
        onClose={() => setFormOpen(false)}
        onSaved={() => {
          setFormOpen(false);
          onChanged();
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        title="Delete group"
        message={
          <>
            Delete group <strong>{deleting?.name}</strong>? The servers are kept; tasks targeting this group no longer run on its members.
          </>
        }
        busy={busy}
        onConfirm={doDelete}
        onClose={() => setDeleting(null)}
      />
    </Section>
  );
}
