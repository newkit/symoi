import type { Platform, SnmpInput, SnmpInterface, SnmpLevel, SnmpVersion, SnmpView } from "../api/types";

export const AUTH_PROTOCOLS = ["MD5", "SHA", "SHA-224", "SHA-256", "SHA-384", "SHA-512"] as const;
export const PRIV_PROTOCOLS = ["DES", "AES", "AES-192", "AES-256"] as const;

export const PLATFORM_LABELS: Record<Platform, string> = {
  "": "Detect",
  fs_fsos: "FS (FSOS: S3900, S5850, …)",
  lenovo_cnos: "Lenovo CNOS (NE2572, NE0152T, …)",
  lenovo_enos: "Lenovo ENOS (G8272, …)",
  generic: "Other / generic",
};

/** Help texts of the SNMP fields (shown in the device dialog). */
export const SNMP_HELP = {
  version: "SNMP version the device speaks. v2c is the common read-only setup; v3 adds authentication and encryption.",
  port: "UDP port of the SNMP agent (1–65535, usually 161).",
  community: "Read-only community string (v1 / v2c), 1–64 printable characters without spaces, quotes or backslashes. Empty: the global default from the settings.",
  user: "SNMPv3 user name, 1–32 printable characters without spaces, quotes or backslashes.",
  level: "noAuthNoPriv: user name only · authNoPriv: authenticated · authPriv: authenticated and encrypted (recommended).",
  passphrase: "8–64 printable characters without spaces, quotes or backslashes.",
};

/** Characters allowed in communities, user names and passphrases (backend: snmp.rs token_ok). */
const TOKEN = /^[!#-[\]-~]+$/;

export interface SnmpForm {
  enabled: boolean;
  version: SnmpVersion;
  port: string;
  /** use the global default community (sends "" to remove an own one) */
  useDefault: boolean;
  community: string;
  user: string;
  level: SnmpLevel;
  auth_protocol: string;
  auth_password: string;
  priv_protocol: string;
  priv_password: string;
}

export function snmpForm(v: SnmpView | null, enabledByDefault = false): SnmpForm {
  return {
    enabled: v !== null || enabledByDefault,
    version: v?.version ?? "2c",
    port: String(v?.port ?? 161),
    useDefault: v ? !v.community_set : true,
    community: "",
    user: v?.user ?? "",
    level: v?.level ?? "authPriv",
    auth_protocol: v?.auth_protocol || "SHA",
    auth_password: "",
    priv_protocol: v?.priv_protocol || "AES",
    priv_password: "",
  };
}

/** Same rules as the backend; stored secrets count as set. Null = valid. */
export function validateSnmp(f: SnmpForm, stored: SnmpView | null): string | null {
  if (!f.enabled) return null;
  const port = Number(f.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) return "SNMP port must be between 1 and 65535";
  const tok = (s: string, min: number, max: number) => s.length >= min && s.length <= max && TOKEN.test(s);
  if (f.version !== "3") {
    if (!f.useDefault && f.community && !tok(f.community, 1, 64)) return "Community: 1–64 printable characters without spaces, quotes or backslashes";
    if (!f.useDefault && !f.community && !stored?.community_set) return "Enter a community string or use the global default";
    return null;
  }
  if (!tok(f.user.trim(), 1, 32)) return "SNMPv3 user: 1–32 printable characters without spaces, quotes or backslashes";
  const pass = (value: string, isSet: boolean | undefined, what: string) => {
    if (value) return tok(value, 8, 64) ? null : `${what} passphrase: 8–64 printable characters without spaces, quotes or backslashes`;
    return isSet ? null : `${what} passphrase is required for ${f.level}`;
  };
  if (f.level !== "noAuthNoPriv") {
    const e = pass(f.auth_password, stored?.auth_password_set, "Authentication");
    if (e) return e;
  }
  if (f.level === "authPriv") {
    const e = pass(f.priv_password, stored?.priv_password_set, "Privacy");
    if (e) return e;
  }
  return null;
}

/** A switch is reached over SSH, SNMP or both; servers always use SSH. Null = valid. */
export function deviceAccessError(isSwitch: boolean, ssh: boolean, snmp: boolean): string | null {
  return isSwitch && !ssh && !snmp ? "A switch needs SSH access, SNMP access or both" : null;
}

/** The `snmp` part of the device body: empty secret fields keep the stored ones. */
export function snmpInput(f: SnmpForm): SnmpInput {
  if (!f.enabled) return { enabled: false };
  const body: SnmpInput = { enabled: true, version: f.version, port: Number(f.port) };
  if (f.version === "3") {
    body.user = f.user.trim();
    body.level = f.level;
    body.auth_protocol = f.auth_protocol as SnmpInput["auth_protocol"];
    body.priv_protocol = f.priv_protocol as SnmpInput["priv_protocol"];
    if (f.auth_password) body.auth_password = f.auth_password;
    if (f.priv_password) body.priv_password = f.priv_password;
  } else if (f.useDefault) {
    body.community = "";
  } else if (f.community) {
    body.community = f.community;
  }
  return body;
}

/** "10G", "100M", "2.5G" */
export function formatSpeed(mbps: number | null): string {
  if (mbps == null) return "–";
  if (mbps >= 1000) return `${+(mbps / 1000).toFixed(1)}G`;
  return `${mbps}M`;
}

export function formatOctets(n: number | null): string {
  if (n == null) return "–";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${i === 0 ? v : v.toFixed(1)} ${units[i]}`;
}

export function formatUptime(seconds: number | null): string {
  if (seconds == null) return "–";
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
}

/** Physical-looking ports first (Ethernet), then the rest; loopback hidden on request. */
export function visibleInterfaces(list: SnmpInterface[], opts: { onlyUp?: boolean; hideVirtual?: boolean; query?: string }): SnmpInterface[] {
  const q = (opts.query ?? "").trim().toLowerCase();
  // IANAifType: 6 ethernetCsmacd, 117 gigabitEthernet, 62 fastEther, 69 fastEtherFX, 161 ieee8023adLag
  const physical = (i: SnmpInterface) => i.if_type == null || [6, 62, 69, 117, 161].includes(i.if_type);
  return list.filter(
    (i) =>
      (!opts.onlyUp || i.oper === "up") &&
      (!opts.hideVirtual || physical(i)) &&
      (!q || [i.name, i.descr, i.alias, i.mac ?? ""].some((s) => s.toLowerCase().includes(q))),
  );
}

export function portCounts(list: SnmpInterface[]): { up: number; down: number; disabled: number } {
  return {
    up: list.filter((i) => i.oper === "up").length,
    down: list.filter((i) => i.oper !== "up" && i.admin !== "down").length,
    disabled: list.filter((i) => i.admin === "down").length,
  };
}

/** "v3 user monitor", "own community", "default community" (devices list). */
export function snmpAuthLabel(s: { snmp: SnmpView | null }): string {
  if (!s.snmp) return "–";
  if (s.snmp.version === "3") return `v3 user ${s.snmp.user}`;
  return s.snmp.community_set ? "own community" : "default community";
}
