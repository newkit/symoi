import { useEffect, useState, type FormEvent } from "react";
import { CheckCircle2, ListRestart, Loader2, Plug, Save, Sparkles, XCircle } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { LlmModel, LlmSettings, LlmSettingsInput } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { useToast } from "./Toast";
import { ErrorBox, Section, Spinner, Toggle } from "./ui";

const MODEL_SUGGESTIONS = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];

interface Form {
  enabled: boolean;
  provider: "anthropic" | "openai";
  base_url: string;
  model: string;
  api_key: string; // new key; "" = keep
  remove_key: boolean;
  effort: string;
  max_input_chars: string;
  max_output_tokens: string;
  timeout_seconds: string;
}

function toForm(s: LlmSettings): Form {
  return {
    enabled: s.enabled,
    provider: s.provider,
    base_url: s.base_url,
    model: s.model,
    api_key: "",
    remove_key: false,
    effort: s.effort,
    max_input_chars: String(s.max_input_chars),
    max_output_tokens: String(s.max_output_tokens),
    timeout_seconds: String(s.timeout_seconds),
  };
}

/** Options for the model dropdown: the found models, plus the current model if the provider did not list it. */
export function modelOptions(models: LlmModel[], current: string): { value: string; label: string }[] {
  const opts = models.map((m) => ({ value: m.id, label: m.name && m.name !== m.id ? `${m.name} (${m.id})` : m.id }));
  if (current && !models.some((m) => m.id === current)) opts.unshift({ value: current, label: `${current} (not in list)` });
  return opts;
}

/** Form -> API input, or an error message. */
export function llmFormToInput(f: Form): LlmSettingsInput | string {
  const num = (v: string, name: string, min: number, max: number): number | string => {
    const n = Number(v);
    return Number.isInteger(n) && n >= min && n <= max ? n : `${name} must be a whole number between ${min} and ${max}`;
  };
  const maxIn = num(f.max_input_chars, "Max input characters", 1000, 2_000_000);
  const maxOut = num(f.max_output_tokens, "Max output tokens", 256, 128_000);
  const timeout = num(f.timeout_seconds, "Timeout", 10, 1800);
  for (const v of [maxIn, maxOut, timeout]) if (typeof v === "string") return v;
  if (!f.model.trim()) return "Model is required";
  if (f.base_url.trim() && !/^https?:\/\//.test(f.base_url.trim())) return "Base URL must start with http:// or https://";
  return {
    enabled: f.enabled,
    provider: f.provider,
    base_url: f.base_url.trim(),
    model: f.model.trim(),
    api_key: f.remove_key ? "" : f.api_key.trim() ? f.api_key.trim() : null,
    effort: f.provider === "anthropic" ? f.effort : "",
    max_input_chars: maxIn as number,
    max_output_tokens: maxOut as number,
    timeout_seconds: timeout as number,
  };
}

export function LlmSettingsSection() {
  const res = useAsync(() => api.getLlmSettings(), []);
  const toast = useToast();
  const [f, setF] = useState<Form | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [test, setTest] = useState<{ success: boolean; message: string } | "pending" | null>(null);
  const [models, setModels] = useState<LlmModel[] | null>(null);
  const [modelsBusy, setModelsBusy] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [manual, setManual] = useState(false);

  useEffect(() => {
    if (res.data) setF(toForm(res.data));
  }, [res.data]);

  const set = <K extends keyof Form>(k: K, v: Form[K]) => {
    setF((x) => (x ? { ...x, [k]: v } : x));
    // a fetched model list belongs to the provider, URL and key it was fetched with
    if (k === "provider" || k === "base_url" || k === "api_key" || k === "remove_key") {
      setModels(null);
      setModelsError(null);
    }
  };

  const queryModels = async () => {
    if (!f) return;
    // the model itself is not needed to list models
    const input = llmFormToInput({ ...f, model: f.model.trim() || "-" });
    if (typeof input === "string") return setModelsError(input);
    setModelsBusy(true);
    setModelsError(null);
    try {
      const r = await api.listLlmModels(input);
      setModels(r.models);
      setManual(false);
      if (r.models.length === 0) setModelsError("The provider returned no models");
      else if (!f.model.trim()) set("model", r.models[0].id);
    } catch (err) {
      setModels(null);
      setModelsError(errorMessage(err));
    } finally {
      setModelsBusy(false);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!f) return;
    const input = llmFormToInput(f);
    if (typeof input === "string") return setError(input);
    setSaving(true);
    setError(null);
    try {
      const saved = await api.putLlmSettings(input);
      res.setData(saved);
      toast.success("LLM settings saved");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const runTest = async () => {
    if (!f) return;
    const input = llmFormToInput(f);
    if (typeof input === "string") return setError(input);
    setTest("pending");
    try {
      setTest(await api.testLlm(input));
    } catch (err) {
      setTest({ success: false, message: errorMessage(err) });
    }
  };

  const s = res.data;
  return (
    <Section
      title={
        <span className="inline-flex items-center gap-1.5">
          <Sparkles className="size-4 text-violet-500" /> LLM for log analysis
        </span>
      }
    >
      {res.loading && <Spinner />}
      {res.error && !f && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
      {f && s && (
        <form onSubmit={submit} className="space-y-4">
          {error && <ErrorBox error={error} />}
          <p className="text-sm text-zinc-600 dark:text-zinc-400">
            The <em>Log analysis</em> task sends collected log lines (by default only lines flagged as errors/warnings, up to the size limit
            below) to this provider and stores its verdict. Use a local OpenAI-compatible server (e.g. Ollama) if logs must not leave your
            network.
          </p>
          <Toggle checked={f.enabled} onChange={(v) => set("enabled", v)} label="Enable LLM log analysis" />
          <div className="grid gap-4 md:grid-cols-2">
            <div>
              <label className="label" htmlFor="llm-provider">
                Provider
              </label>
              <select id="llm-provider" className="input" value={f.provider} onChange={(e) => set("provider", e.target.value as Form["provider"])}>
                <option value="anthropic">Anthropic (Claude)</option>
                <option value="openai">OpenAI-compatible (Ollama, vLLM, …)</option>
              </select>
            </div>
            <div>
              <div className="flex items-center justify-between gap-2">
                <label className="label" htmlFor="llm-model">
                  Model
                </label>
                <span className="mb-1 flex items-center gap-2 text-xs">
                  {models && models.length > 0 && (
                    <button type="button" className="text-sky-700 hover:underline dark:text-sky-300" onClick={() => setManual((m) => !m)}>
                      {manual ? "Choose from list" : "Enter manually"}
                    </button>
                  )}
                  <button type="button" className="inline-flex items-center gap-1 text-sky-700 hover:underline disabled:opacity-50 dark:text-sky-300" onClick={queryModels} disabled={modelsBusy} title="Fetch the models the provider offers">
                    {modelsBusy ? <Loader2 className="size-3.5 animate-spin" /> : <ListRestart className="size-3.5" />} Query models
                  </button>
                </span>
              </div>
              {models && models.length > 0 && !manual ? (
                <select id="llm-model" className="input" value={f.model} onChange={(e) => set("model", e.target.value)}>
                  {modelOptions(models, f.model).map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              ) : (
                <>
                  <input id="llm-model" className="input" list="llm-models" value={f.model} onChange={(e) => set("model", e.target.value)} />
                  <datalist id="llm-models">
                    {(models ?? (f.provider === "anthropic" ? MODEL_SUGGESTIONS.map((m) => ({ id: m, name: m })) : [])).map((m) => (
                      <option key={m.id} value={m.id} />
                    ))}
                  </datalist>
                </>
              )}
              {modelsError && <p className="mt-1 text-xs text-red-600 dark:text-red-400">{modelsError}</p>}
              {models && models.length > 0 && !modelsError && <p className="help">{models.length} model{models.length === 1 ? "" : "s"} found.</p>}
            </div>
            <div>
              <label className="label" htmlFor="llm-url">
                Base URL
              </label>
              <input
                id="llm-url"
                className="input"
                value={f.base_url}
                onChange={(e) => set("base_url", e.target.value)}
                placeholder={f.provider === "anthropic" ? "https://api.anthropic.com (default)" : "http://localhost:11434/v1 (default)"}
              />
            </div>
            <div>
              <label className="label" htmlFor="llm-key">
                API key
              </label>
              <input
                id="llm-key"
                className="input"
                type="password"
                autoComplete="new-password"
                value={f.api_key}
                disabled={f.remove_key}
                onChange={(e) => set("api_key", e.target.value)}
                placeholder={s.has_api_key ? "•••••••• stored – leave empty to keep" : f.provider === "openai" ? "optional" : "required"}
              />
              {s.has_api_key && (
                <label className="mt-1 flex items-center gap-1.5 text-xs text-zinc-600 dark:text-zinc-400">
                  <input type="checkbox" checked={f.remove_key} onChange={(e) => set("remove_key", e.target.checked)} /> remove the stored key
                </label>
              )}
            </div>
            {f.provider === "anthropic" && (
              <div>
                <label className="label" htmlFor="llm-effort">
                  Effort
                </label>
                <select id="llm-effort" className="input" value={f.effort} onChange={(e) => set("effort", e.target.value)}>
                  <option value="">model default</option>
                  {["low", "medium", "high", "xhigh", "max"].map((x) => (
                    <option key={x} value={x}>
                      {x}
                    </option>
                  ))}
                </select>
                <p className="help">How thoroughly the model reasons – higher is slower and uses more tokens.</p>
              </div>
            )}
            <div>
              <label className="label" htmlFor="llm-in">
                Max input characters
              </label>
              <input id="llm-in" className="input" type="number" min={1000} step={1000} value={f.max_input_chars} onChange={(e) => set("max_input_chars", e.target.value)} />
              <p className="help">Size limit of the log excerpt per analysis (newest lines are kept).</p>
            </div>
            <div>
              <label className="label" htmlFor="llm-out">
                Max output tokens
              </label>
              <input id="llm-out" className="input" type="number" min={256} value={f.max_output_tokens} onChange={(e) => set("max_output_tokens", e.target.value)} />
            </div>
            <div>
              <label className="label" htmlFor="llm-timeout">
                Timeout (seconds)
              </label>
              <input id="llm-timeout" className="input" type="number" min={10} value={f.timeout_seconds} onChange={(e) => set("timeout_seconds", e.target.value)} />
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button type="submit" className="btn-primary" disabled={saving}>
              <Save className="size-4" /> {saving ? "Saving…" : "Save LLM settings"}
            </button>
            <button type="button" className="btn-secondary" onClick={runTest} disabled={test === "pending"}>
              {test === "pending" ? <Loader2 className="size-4 animate-spin" /> : <Plug className="size-4" />} Test connection
            </button>
            {test && test !== "pending" && (
              <span className={`inline-flex items-center gap-1 text-sm ${test.success ? "text-emerald-700 dark:text-emerald-400" : "text-red-700 dark:text-red-400"}`}>
                {test.success ? <CheckCircle2 className="size-4" /> : <XCircle className="size-4" />}
                {test.message}
              </span>
            )}
          </div>
        </form>
      )}
    </Section>
  );
}
