import type { ChannelKind, NotificationChannel, NotificationChannelInput, MinSeverity } from "../api/types";

export const CHANNEL_KINDS: ChannelKind[] = ["email", "ntfy", "gotify", "webhook"];

export const KIND_LABELS: Record<ChannelKind, string> = {
  email: "Email (SMTP)",
  webhook: "Webhook",
  ntfy: "ntfy",
  gotify: "Gotify",
};

export type FieldType = "text" | "number" | "secret" | "select" | "list";

export interface FieldSpec {
  key: string;
  label: string;
  type: FieldType;
  required?: boolean;
  placeholder?: string;
  help?: string;
  options?: { value: string; label: string }[];
}

/** Form fields per channel kind (keys = the backend's config fields). */
export const CHANNEL_FIELDS: Record<ChannelKind, FieldSpec[]> = {
  email: [
    { key: "host", label: "SMTP server", type: "text", required: true, placeholder: "smtp.example.org" },
    {
      key: "security",
      label: "Encryption",
      type: "select",
      options: [
        { value: "starttls", label: "STARTTLS (port 587)" },
        { value: "tls", label: "TLS (port 465)" },
        { value: "none", label: "none (port 25, local relays only)" },
      ],
    },
    { key: "port", label: "Port", type: "number", placeholder: "default of the encryption" },
    { key: "username", label: "User name", type: "text", help: "Empty: send without login." },
    { key: "password", label: "Password", type: "secret" },
    { key: "from", label: "From", type: "text", required: true, placeholder: "Symoi <symoi@example.org>" },
    { key: "to", label: "To", type: "list", required: true, placeholder: "ops@example.org, oncall@example.org", help: "Separated by commas or new lines (up to 20)." },
  ],
  webhook: [
    { key: "url", label: "URL", type: "text", required: true, placeholder: "https://hooks.example.org/symoi", help: "Receives a JSON POST per message (see docs/API.md)." },
    { key: "authorization", label: "Authorization header", type: "secret", placeholder: "Bearer …", help: "Optional." },
  ],
  ntfy: [
    { key: "server", label: "Server", type: "text", placeholder: "https://ntfy.sh" },
    { key: "topic", label: "Topic", type: "text", required: true, placeholder: "symoi-alerts", help: "Letters, digits, - and _. On ntfy.sh anyone who knows the topic can read it – choose a hard to guess name or use a token." },
    { key: "token", label: "Access token", type: "secret", help: "Optional (protected topics)." },
  ],
  gotify: [
    { key: "url", label: "Server URL", type: "text", required: true, placeholder: "https://gotify.example.org" },
    { key: "token", label: "Application token", type: "secret", required: true },
  ],
};

export type ConfigForm = Record<string, string>;

function splitList(v: string): string[] {
  return v.split(/[,;\n]/).map((x) => x.trim()).filter(Boolean);
}

/** Form values of a channel (secrets are never known: empty). */
export function formFromConfig(kind: ChannelKind, config: Record<string, unknown> = {}): ConfigForm {
  const out: ConfigForm = {};
  for (const f of CHANNEL_FIELDS[kind]) {
    const v = config[f.key];
    if (f.type === "secret") out[f.key] = "";
    else if (Array.isArray(v)) out[f.key] = v.join(", ");
    else if (v === null || v === undefined) out[f.key] = f.type === "select" ? (f.options?.[0]?.value ?? "") : "";
    else out[f.key] = String(v);
  }
  return out;
}

/**
 * Config for the API. Secrets: a typed value replaces the stored one, an
 * empty field keeps it (left out), `clear` removes it ("").
 */
export function buildConfig(kind: ChannelKind, form: ConfigForm, clear: ReadonlySet<string> = new Set()): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const f of CHANNEL_FIELDS[kind]) {
    const raw = form[f.key] ?? "";
    const v = raw.trim();
    switch (f.type) {
      case "secret":
        if (clear.has(f.key)) out[f.key] = "";
        else if (raw !== "") out[f.key] = raw;
        break;
      case "number":
        if (v !== "") out[f.key] = Number(v);
        break;
      case "list":
        out[f.key] = splitList(v);
        break;
      default:
        if (v !== "") out[f.key] = v;
    }
  }
  return out;
}

/** Labels of required fields that are empty (a stored secret counts as set). */
export function missingFields(kind: ChannelKind, form: ConfigForm, secretsSet: readonly string[] = []): string[] {
  return CHANNEL_FIELDS[kind]
    .filter((f) => f.required)
    .filter((f) => {
      const v = (form[f.key] ?? "").trim();
      if (f.type === "secret") return v === "" && !secretsSet.includes(f.key);
      if (f.type === "list") return splitList(v).length === 0;
      return v === "";
    })
    .map((f) => f.label);
}

function host(url: unknown): string {
  try {
    return new URL(String(url)).host;
  } catch {
    return String(url ?? "");
  }
}

/** Short description of where a channel delivers to. */
export function channelTarget(ch: Pick<NotificationChannel, "kind" | "config">): string {
  const c = ch.config;
  switch (ch.kind) {
    case "email":
      return Array.isArray(c.to) ? c.to.join(", ") : "";
    case "ntfy":
      return `${host(c.server ?? "https://ntfy.sh")}/${String(c.topic ?? "")}`;
    case "gotify":
    case "webhook":
      return host(c.url);
  }
}

const HHMM = /^([01]?\d|2[0-3]):[0-5]\d$/;

/** Problem with the quiet hours (both or none, HH:MM) or null. */
export function quietHoursProblem(start: string, end: string): string | null {
  const s = start.trim();
  const e = end.trim();
  if (!s && !e) return null;
  if (!s || !e) return "quiet hours need a start and an end";
  if (!HHMM.test(s) || !HHMM.test(e)) return "times as HH:MM";
  return null;
}

/** "22:00–07:00" or null. */
export function quietHoursLabel(ch: Pick<NotificationChannel, "quiet_start" | "quiet_end">): string | null {
  return ch.quiet_start && ch.quiet_end ? `${ch.quiet_start}–${ch.quiet_end}` : null;
}

export interface ChannelForm {
  name: string;
  kind: ChannelKind;
  enabled: boolean;
  config: ConfigForm;
  clear: Set<string>;
  min_severity: MinSeverity;
  notify_recovery: boolean;
  repeat: string; // minutes, "" = never
  quiet_start: string;
  quiet_end: string;
}

export function emptyForm(kind: ChannelKind = "email"): ChannelForm {
  return {
    name: "", kind, enabled: true, config: formFromConfig(kind), clear: new Set(),
    min_severity: "warning", notify_recovery: true, repeat: "", quiet_start: "", quiet_end: "",
  };
}

export function formFromChannel(ch: NotificationChannel): ChannelForm {
  return {
    name: ch.name, kind: ch.kind, enabled: ch.enabled, config: formFromConfig(ch.kind, ch.config), clear: new Set(),
    min_severity: ch.min_severity, notify_recovery: ch.notify_recovery, repeat: ch.repeat_minutes?.toString() ?? "",
    quiet_start: ch.quiet_start ?? "", quiet_end: ch.quiet_end ?? "",
  };
}

export function inputFromForm(f: ChannelForm): NotificationChannelInput {
  return {
    name: f.name.trim(),
    kind: f.kind,
    enabled: f.enabled,
    config: buildConfig(f.kind, f.config, f.clear),
    min_severity: f.min_severity,
    notify_recovery: f.notify_recovery,
    repeat_minutes: f.repeat.trim() ? Number(f.repeat) : null,
    quiet_start: f.quiet_start.trim() || null,
    quiet_end: f.quiet_end.trim() || null,
  };
}
