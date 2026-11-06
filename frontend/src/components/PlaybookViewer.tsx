import { useEffect, useState } from "react";
import { Check, ChevronDown, ChevronRight, Copy, FileCode } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { PlaybookSource, TaskKind } from "../api/types";
import { copyText } from "../lib/clipboard";
import { ErrorBox, Spinner } from "./ui";

// Playbooks only change on deployment, so cache them for the page lifetime.
const cache = new Map<TaskKind, PlaybookSource>();

/** Classify a YAML line for lightweight highlighting. */
export function playbookLineClass(line: string): "comment" | "name" | "plain" {
  const t = line.trimStart();
  if (t.startsWith("#") || t === "---") return "comment";
  if (/^-?\s*name:/.test(t)) return "name";
  return "plain";
}

const LINE_STYLE = {
  comment: "text-zinc-500 italic",
  name: "font-semibold text-sky-700 dark:text-sky-300",
  plain: "",
} as const;

/** Collapsible, read-only view of the ansible playbook behind a task kind. */
export function PlaybookViewer({ kind, playbook }: { kind: TaskKind; playbook: string }) {
  const [open, setOpen] = useState(false);
  const [source, setSource] = useState<PlaybookSource | null>(cache.get(kind) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    setSource(cache.get(kind) ?? null);
    setError(null);
  }, [kind]);

  useEffect(() => {
    if (!open || cache.has(kind)) return;
    let cancelled = false;
    api
      .getPlaybook(kind)
      .then((p) => {
        cache.set(kind, p);
        if (!cancelled) setSource(p);
      })
      .catch((e) => !cancelled && setError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, [open, kind]);

  const copy = async () => {
    if (!source) return;
    await copyText(source.content);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const lines = source?.content.replace(/\n$/, "").split("\n") ?? [];

  return (
    <div className="mt-2">
      <button
        type="button"
        className="inline-flex items-center gap-1 text-xs font-medium text-sky-700 hover:underline dark:text-sky-300"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
      >
        {open ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
        <FileCode className="size-3.5" />
        {open ? "Hide" : "Show"} playbook <code className="font-mono">{playbook}</code>
      </button>

      {open && (
        <div className="mt-2 overflow-hidden rounded-md border border-zinc-200 dark:border-zinc-700">
          <div className="flex items-center justify-between gap-2 border-b border-zinc-200 bg-zinc-100 px-3 py-1.5 text-xs dark:border-zinc-700 dark:bg-zinc-800">
            <span className="truncate font-mono text-zinc-600 dark:text-zinc-400" title={source?.path}>
              {source?.path ?? playbook}
            </span>
            <button type="button" className="inline-flex shrink-0 items-center gap-1 hover:underline disabled:opacity-50" onClick={copy} disabled={!source}>
              {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
              {copied ? "Copied" : "Copy"}
            </button>
          </div>
          {error && (
            <div className="p-3">
              <ErrorBox error={error} />
            </div>
          )}
          {!error && !source && (
            <div className="p-3">
              <Spinner label="Loading playbook…" />
            </div>
          )}
          {source && (
            <pre className="max-h-96 overflow-auto bg-white py-2 font-mono text-xs leading-5 dark:bg-zinc-950" aria-label={`Playbook ${playbook}`}>
              <code>
                {lines.map((line, i) => (
                  <div key={i} className="flex">
                    <span className="w-10 shrink-0 select-none pr-3 text-right text-zinc-400">{i + 1}</span>
                    <span className={`whitespace-pre pr-3 ${LINE_STYLE[playbookLineClass(line)]}`}>{line || " "}</span>
                  </div>
                ))}
              </code>
            </pre>
          )}
          <p className="border-t border-zinc-200 bg-zinc-50 px-3 py-1.5 text-xs text-zinc-500 dark:border-zinc-700 dark:bg-zinc-900">
            Read-only. The parameters of this task are passed to the playbook as extra vars, together with{" "}
            <code className="font-mono">output_file</code>, <code className="font-mono">output_dir</code> and{" "}
            <code className="font-mono">use_become</code> set by the backend.
          </p>
        </div>
      )}
    </div>
  );
}
