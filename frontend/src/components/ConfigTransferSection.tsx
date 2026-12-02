import { useRef, useState } from "react";
import { AlertTriangle, Download, Loader2, Upload } from "lucide-react";
import { api, errorMessage } from "../api/client";
import type { ConfigFile, ImportReport } from "../api/types";
import { describeFile, exportFileName, parseConfigFile, summarizeReport } from "../lib/configTransfer";
import { ConfirmDialog } from "./Modal";
import { useToast } from "./Toast";
import { ErrorBox, Section, Toggle } from "./ui";

type Mode = "merge" | "replace";

/**
 * Settings → Export / import: the whole configuration (servers, groups, SSH keys,
 * tasks incl. own playbooks, settings, LLM settings, mutes) as a JSON file.
 * Import always runs a dry run first and asks for confirmation.
 */
export function ConfigTransferSection() {
  const toast = useToast();
  const fileInput = useRef<HTMLInputElement>(null);
  const [secrets, setSecrets] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [file, setFile] = useState<{ name: string; config: ConfigFile } | null>(null);
  const [mode, setMode] = useState<Mode>("merge");
  const [preview, setPreview] = useState<ImportReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const doExport = async () => {
    setExporting(true);
    try {
      const config = await api.exportConfig(secrets);
      const blob = new Blob([JSON.stringify(config, null, 2) + "\n"], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = exportFileName(secrets);
      a.click();
      URL.revokeObjectURL(url);
      toast.success(`Configuration exported (${describeFile(config)})`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setExporting(false);
    }
  };

  const chooseFile = async (f: File | undefined) => {
    setError(null);
    setPreview(null);
    if (!f) return setFile(null);
    try {
      setFile({ name: f.name, config: parseConfigFile(await f.text()) });
    } catch (e) {
      setFile(null);
      setError(`${f.name}: ${(e as Error).message}`);
    }
  };

  /** Dry run first: shows what would change, then the confirmation. */
  const checkImport = async () => {
    if (!file) return;
    setBusy(true);
    setError(null);
    try {
      setPreview(await api.importConfig(file.config, mode, true));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const doImport = async () => {
    if (!file) return;
    setBusy(true);
    try {
      const r = await api.importConfig(file.config, mode, false);
      toast.success(`Configuration imported: ${summarizeReport(r).join("; ")}`);
      r.warnings.forEach((w) => toast.error(w));
      setPreview(null);
      setFile(null);
      if (fileInput.current) fileInput.current.value = "";
    } catch (e) {
      setPreview(null);
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section title="Export / import configuration">
      <div className="grid gap-6 md:grid-cols-2">
        <div className="space-y-3">
          <h3 className="text-sm font-medium">Export</h3>
          <p className="text-sm text-zinc-600 dark:text-zinc-400">
            Servers, groups, SSH keys, tasks (incl. own playbooks), general and LLM settings, mutes and network analysis preferences as a JSON file.
            Collected data (results, logs, runs) is not included.
          </p>
          <Toggle
            checked={secrets}
            onChange={setSecrets}
            label="Include secrets"
            help="Server passwords, private SSH keys and the LLM API key – in plain text. Without them the file can be shared, but restoring needs them again."
          />
          <button type="button" className="btn-secondary" onClick={doExport} disabled={exporting}>
            {exporting ? <Loader2 className="size-4 animate-spin" /> : <Download className="size-4" />} Export configuration
          </button>
        </div>

        <div className="space-y-3">
          <h3 className="text-sm font-medium">Import</h3>
          {error && <ErrorBox error={error} />}
          <input
            ref={fileInput}
            type="file"
            accept="application/json,.json"
            className="block w-full text-sm file:mr-3 file:rounded-md file:border-0 file:bg-zinc-100 file:px-3 file:py-1.5 file:text-sm dark:file:bg-zinc-800"
            onChange={(e) => void chooseFile(e.target.files?.[0])}
            aria-label="Configuration file"
          />
          {file && (
            <p className="text-xs text-zinc-500">
              {describeFile(file.config)}
              {file.config.app_version ? ` · exported by Symoi ${file.config.app_version}` : ""}
              {file.config.includes_secrets ? " · with secrets" : " · without secrets (stored ones are kept)"}
            </p>
          )}
          <fieldset className="space-y-1.5 text-sm">
            <label className="flex items-start gap-2">
              <input type="radio" name="import-mode" className="mt-1" checked={mode === "merge"} onChange={() => setMode("merge")} />
              <span>
                <strong>Merge</strong> – add new objects and update existing ones (by name), keep everything else
              </span>
            </label>
            <label className="flex items-start gap-2">
              <input type="radio" name="import-mode" className="mt-1" checked={mode === "replace"} onChange={() => setMode("replace")} />
              <span>
                <strong>Replace</strong> – afterwards the configuration equals the file; servers not in the file are deleted{" "}
                <span className="text-red-600 dark:text-red-400">with their collected data</span>
              </span>
            </label>
          </fieldset>
          <button type="button" className="btn-primary" onClick={checkImport} disabled={!file || busy}>
            {busy ? <Loader2 className="size-4 animate-spin" /> : <Upload className="size-4" />} Import…
          </button>
        </div>
      </div>

      <ConfirmDialog
        open={preview !== null}
        title={mode === "replace" ? "Replace the configuration?" : "Import the configuration?"}
        confirmLabel="Import"
        busy={busy}
        message={
          preview && (
            <div className="space-y-2">
              <p>
                Importing <strong>{file?.name}</strong> ({mode}) will change:
              </p>
              <ul className="list-disc pl-5">
                {summarizeReport(preview).map((l) => (
                  <li key={l}>{l}</li>
                ))}
              </ul>
              {preview.warnings.map((w) => (
                <p key={w} className="flex items-start gap-1.5 text-amber-700 dark:text-amber-400">
                  <AlertTriangle className="mt-0.5 size-4 shrink-0" /> {w}
                </p>
              ))}
            </div>
          )
        }
        onConfirm={() => void doImport()}
        onClose={() => setPreview(null)}
      />
    </Section>
  );
}
