import type { LogFinding } from "../api/types";

export type SeverityFilter = "all" | "error" | "warning";

/** Map line_no -> severity (error wins over warning on the same line). */
export function findingsByLine(findings: LogFinding[]): Map<number, LogFinding["severity"]> {
  const m = new Map<number, LogFinding["severity"]>();
  for (const f of findings) {
    if (m.get(f.line_no) !== "error") m.set(f.line_no, f.severity);
  }
  return m;
}

export function filterFindings(findings: LogFinding[], sev: SeverityFilter): LogFinding[] {
  return sev === "all" ? findings : findings.filter((f) => f.severity === sev);
}

/** Split log content into numbered lines (1-based, matching LogFinding.line_no). */
export function numberedLines(content: string): { no: number; text: string }[] {
  if (!content) return [];
  const lines = content.split(/\r?\n/);
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines.map((text, i) => ({ no: i + 1, text }));
}
