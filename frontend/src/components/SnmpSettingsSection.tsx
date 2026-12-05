import { useState } from "react";
import { Network, Save, Trash2 } from "lucide-react";
import { api, errorMessage } from "../api/client";
import { useAsync } from "../lib/useAsync";
import { useToast } from "./Toast";
import { ErrorBox, Section, Spinner } from "./ui";

const TOKEN = /^[!#-[\]-~]{1,64}$/;

/** Settings → SNMP (admins): the global default community for v1 / v2c devices. */
export function SnmpSettingsSection() {
  const d = useAsync(() => api.getSnmpDefaults(), []);
  const [community, setCommunity] = useState("");
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const invalid = community !== "" && !TOKEN.test(community);

  const save = async (value: string) => {
    setBusy(true);
    try {
      await api.putSnmpDefaults(value);
      setCommunity("");
      toast.success(value ? "Default community saved" : "Default community removed");
      void d.reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section title={<span className="inline-flex items-center gap-2"><Network className="size-4" /> SNMP</span>}>
      <p className="help mb-3">
        Default read-only community for SNMP v1 / v2c devices that have no community of their own (device dialog: "Use the global default community").
        SNMPv3 credentials are set per device. The community is stored like the other secrets and never shown again.
      </p>
      {d.error && <ErrorBox error={d.error} />}
      {d.loading && <Spinner />}
      {d.data && (
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (community && !invalid) void save(community);
          }}
        >
          <div>
            <label className="label" htmlFor="snmp-default-community">
              Default community
            </label>
            <input
              id="snmp-default-community"
              className="input w-72"
              type="password"
              autoComplete="new-password"
              value={community}
              onChange={(e) => setCommunity(e.target.value)}
              placeholder={d.data.community_set ? "•••••••• (set)" : "not set"}
            />
          </div>
          <button type="submit" className="btn-primary" disabled={busy || !community || invalid}>
            <Save className="size-4" /> Save
          </button>
          {d.data.community_set && (
            <button type="button" className="btn-secondary" disabled={busy} onClick={() => void save("")}>
              <Trash2 className="size-4" /> Remove
            </button>
          )}
          <p className={`help w-full ${invalid ? "text-red-600 dark:text-red-400" : ""}`}>
            1–64 printable characters without spaces, quotes or backslashes.
          </p>
        </form>
      )}
    </Section>
  );
}
