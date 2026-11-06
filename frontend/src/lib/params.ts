import type { TaskParamSpec } from "../api/types";

/** Form-side representation: strings for text/number/list inputs, booleans for checkboxes. */
export type ParamFormValues = Record<string, string | boolean>;

function toFormValue(spec: TaskParamSpec, value: unknown): string | boolean {
  switch (spec.type) {
    case "boolean":
      return typeof value === "boolean" ? value : value === "true";
    case "number":
      return typeof value === "number" && Number.isFinite(value) ? String(value) : typeof value === "string" ? value : "";
    case "string_list":
      if (Array.isArray(value)) return value.map((v) => String(v)).join("\n");
      return typeof value === "string" ? value : "";
    case "string":
    default:
      return value === null || value === undefined ? "" : String(value);
  }
}

/** Default parameter values (API representation) from a kind's param spec. */
export function buildParamDefaults(specs: TaskParamSpec[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const s of specs) {
    const d = s.default;
    switch (s.type) {
      case "boolean":
        out[s.key] = typeof d === "boolean" ? d : false;
        break;
      case "number":
        out[s.key] = typeof d === "number" ? d : null;
        break;
      case "string_list":
        out[s.key] = Array.isArray(d) ? d.map(String) : [];
        break;
      default:
        out[s.key] = d === null || d === undefined ? "" : String(d);
    }
  }
  return out;
}

/** Form values for the given spec: existing parameters override defaults. */
export function paramsToForm(specs: TaskParamSpec[], existing?: Record<string, unknown> | null): ParamFormValues {
  const defaults = buildParamDefaults(specs);
  const out: ParamFormValues = {};
  for (const s of specs) {
    const v = existing && s.key in existing ? existing[s.key] : defaults[s.key];
    out[s.key] = toFormValue(s, v);
  }
  return out;
}

export interface ParamConversion {
  params: Record<string, unknown>;
  errors: Record<string, string>;
}

/** Convert form values back to API parameters, validating numbers. */
export function formToParams(specs: TaskParamSpec[], form: ParamFormValues): ParamConversion {
  const params: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  for (const s of specs) {
    const raw = form[s.key];
    switch (s.type) {
      case "boolean":
        params[s.key] = raw === true;
        break;
      case "number": {
        const str = typeof raw === "string" ? raw.trim() : "";
        if (str === "") {
          params[s.key] = typeof s.default === "number" ? s.default : null;
        } else {
          const n = Number(str);
          if (!Number.isFinite(n)) errors[s.key] = "Must be a number";
          else params[s.key] = n;
        }
        break;
      }
      case "string_list":
        params[s.key] = (typeof raw === "string" ? raw : "")
          .split("\n")
          .map((l) => l.trim())
          .filter((l) => l.length > 0);
        break;
      default:
        params[s.key] = typeof raw === "string" ? raw : "";
    }
  }
  return { params, errors };
}
