import type { SnmpLevel, SnmpVersion, SnmpView } from "../api/types";
import { AUTH_PROTOCOLS, PRIV_PROTOCOLS, SNMP_HELP, type SnmpForm } from "../lib/snmp";
import { Toggle } from "./ui";

/** SNMP part of the device dialog (grid columns of the server form). */
export function SnmpFields({
  f,
  stored,
  isSwitch,
  defaultSet,
  onChange,
}: {
  f: SnmpForm;
  stored: SnmpView | null;
  isSwitch: boolean;
  /** a global default community exists (null = unknown, e.g. not admin) */
  defaultSet: boolean | null;
  onChange: (f: SnmpForm) => void;
}) {
  const set = <K extends keyof SnmpForm>(k: K, v: SnmpForm[K]) => onChange({ ...f, [k]: v });
  const secret = (isSet: boolean | undefined) => (isSet ? "•••••••• (unchanged)" : "");
  return (
    <fieldset className="grid gap-4 rounded-md border border-zinc-200 p-3 sm:col-span-6 sm:grid-cols-6 dark:border-zinc-800">
      <legend className="label px-1">SNMP</legend>
      <div className="sm:col-span-6">
        {isSwitch ? (
          <Toggle
            checked={f.enabled}
            onChange={(v) => set("enabled", v)}
            label="Poll over SNMP"
            help="System information and all ports, read with SNMP. Enable read-only SNMP on the switch for this host."
          />
        ) : (
          <Toggle checked={f.enabled} onChange={(v) => set("enabled", v)} label="Also poll over SNMP" help="Interfaces and system information from the server's SNMP agent, in addition to SSH." />
        )}
      </div>
      {f.enabled && (
        <>
          <div className="sm:col-span-3">
            <label className="label" htmlFor="snmp-version">
              Version
            </label>
            <select id="snmp-version" className="input" value={f.version} onChange={(e) => set("version", e.target.value as SnmpVersion)}>
              <option value="2c">v2c (community)</option>
              <option value="1">v1 (community)</option>
              <option value="3">v3 (user, authentication, encryption)</option>
            </select>
            <p className="help">{SNMP_HELP.version}</p>
          </div>
          <div className="sm:col-span-3">
            <label className="label" htmlFor="snmp-port">
              SNMP port
            </label>
            <input id="snmp-port" className="input" type="number" min={1} max={65535} value={f.port} onChange={(e) => set("port", e.target.value)} />
            <p className="help">{SNMP_HELP.port}</p>
          </div>
          {f.version !== "3" ? (
            <div className="sm:col-span-6">
              <Toggle
                checked={f.useDefault}
                onChange={(v) => set("useDefault", v)}
                label="Use the global default community"
                help={defaultSet === false ? "No global default is set yet (Settings → SNMP)." : "Set in Settings → SNMP."}
              />
              {!f.useDefault && (
                <div className="mt-2">
                  <label className="label" htmlFor="snmp-community">
                    Community
                  </label>
                  <input
                    id="snmp-community"
                    className="input"
                    type="password"
                    autoComplete="new-password"
                    value={f.community}
                    onChange={(e) => set("community", e.target.value)}
                    placeholder={secret(stored?.community_set)}
                  />
                  <p className="help">{SNMP_HELP.community}</p>
                </div>
              )}
            </div>
          ) : (
            <>
              <div className="sm:col-span-3">
                <label className="label" htmlFor="snmp-user">
                  User
                </label>
                <input id="snmp-user" className="input" value={f.user} onChange={(e) => set("user", e.target.value)} autoComplete="off" />
                <p className="help">{SNMP_HELP.user}</p>
              </div>
              <div className="sm:col-span-3">
                <label className="label" htmlFor="snmp-level">
                  Security level
                </label>
                <select id="snmp-level" className="input" value={f.level} onChange={(e) => set("level", e.target.value as SnmpLevel)}>
                  <option value="authPriv">authPriv</option>
                  <option value="authNoPriv">authNoPriv</option>
                  <option value="noAuthNoPriv">noAuthNoPriv</option>
                </select>
                <p className="help">{SNMP_HELP.level}</p>
              </div>
              {f.level !== "noAuthNoPriv" && (
                <>
                  <div className="sm:col-span-2">
                    <label className="label" htmlFor="snmp-auth-proto">
                      Authentication
                    </label>
                    <select id="snmp-auth-proto" className="input" value={f.auth_protocol} onChange={(e) => set("auth_protocol", e.target.value)}>
                      {AUTH_PROTOCOLS.map((p) => (
                        <option key={p}>{p}</option>
                      ))}
                    </select>
                  </div>
                  <div className="sm:col-span-4">
                    <label className="label" htmlFor="snmp-auth-pass">
                      Authentication passphrase
                    </label>
                    <input id="snmp-auth-pass" className="input" type="password" autoComplete="new-password" value={f.auth_password}
                      onChange={(e) => set("auth_password", e.target.value)} placeholder={secret(stored?.auth_password_set)} />
                    <p className="help">{SNMP_HELP.passphrase}</p>
                  </div>
                </>
              )}
              {f.level === "authPriv" && (
                <>
                  <div className="sm:col-span-2">
                    <label className="label" htmlFor="snmp-priv-proto">
                      Privacy
                    </label>
                    <select id="snmp-priv-proto" className="input" value={f.priv_protocol} onChange={(e) => set("priv_protocol", e.target.value)}>
                      {PRIV_PROTOCOLS.map((p) => (
                        <option key={p}>{p}</option>
                      ))}
                    </select>
                  </div>
                  <div className="sm:col-span-4">
                    <label className="label" htmlFor="snmp-priv-pass">
                      Privacy passphrase
                    </label>
                    <input id="snmp-priv-pass" className="input" type="password" autoComplete="new-password" value={f.priv_password}
                      onChange={(e) => set("priv_password", e.target.value)} placeholder={secret(stored?.priv_password_set)} />
                    <p className="help">{SNMP_HELP.passphrase}</p>
                  </div>
                </>
              )}
            </>
          )}
        </>
      )}
    </fieldset>
  );
}
