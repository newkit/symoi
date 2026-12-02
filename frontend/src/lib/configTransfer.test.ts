import { describe, expect, it } from "vitest";
import type { ImportReport } from "../api/types";
import { describeFile, exportFileName, parseConfigFile, summarizeReport } from "./configTransfer";

const counts = (created = 0, updated = 0, deleted = 0) => ({ created, updated, deleted });

describe("configuration export / import", () => {
  it("parses only Symoi configuration files", () => {
    const c = parseConfigFile(JSON.stringify({ format: "symoi-config", format_version: 1, servers: [{}, {}], groups: [], tasks: [{}], ssh_keys: [{}] }));
    expect(describeFile(c)).toBe("2 servers, 0 groups, 1 task, 1 SSH key");
    expect(() => parseConfigFile("{nope")).toThrow("not valid JSON");
    expect(() => parseConfigFile(JSON.stringify({ format: "other" }))).toThrow("not a Symoi configuration");
    expect(() => parseConfigFile("null")).toThrow("not a Symoi configuration");
  });

  it("names the export file", () => {
    const d = new Date(2026, 11, 2, 9, 5, 7);
    expect(exportFileName(true, d)).toBe("symoi-config-20261202-090507.json");
    expect(exportFileName(false, d)).toBe("symoi-config-20261202-090507-nosecrets.json");
  });

  it("summarizes the changes", () => {
    const r: ImportReport = {
      dry_run: true, mode: "replace", settings_changed: true, llm_changed: false, warnings: [],
      changes: { servers: counts(1, 3, 2), groups: counts(), tasks: counts(0, 25), ssh_keys: counts(), mutes: counts() },
    };
    expect(summarizeReport(r)).toEqual(["servers: 1 new, 3 updated, 2 deleted", "tasks: 25 updated", "general settings changed"]);
    expect(summarizeReport({ ...r, settings_changed: false, changes: { servers: counts(), groups: counts(), tasks: counts(), ssh_keys: counts(), mutes: counts() } })).toEqual(["no changes"]);
  });
});
