import { describe, expect, it } from "vitest";
import type { Vulnerability } from "../api/types";
import { admits, countBySeverity, effectiveFilter, issueLevel, matchesQuery } from "./vulns";

const v = (extra: Partial<Vulnerability> = {}): Vulnerability => ({
  id: "DSA-1", aliases: ["CVE-2024-1"], package: "openssl", binaries: ["libssl3"], installed: "1", fixed: "2",
  summary: "buffer overread", url: null, rating: null, cvss: [], cvss_score: null, severity: "high", ...extra,
});

describe("vulnerability filter", () => {
  it("uses the task override, else the global setting", () => {
    const s = { vuln_min_severity: "high" as const, vuln_only_fixable: true };
    expect(effectiveFilter(s, { filter: { min_severity: null, only_fixable: null } })).toEqual({ min: "high", onlyFixable: true });
    expect(effectiveFilter(s, { filter: { min_severity: "all", only_fixable: false } })).toEqual({ min: "all", onlyFixable: false });
  });

  it("admits by severity and fix like the backend", () => {
    const f = { min: "high" as const, onlyFixable: true };
    expect(admits(f, v())).toBe(true);
    expect(admits(f, v({ severity: "critical" }))).toBe(true);
    expect(admits(f, v({ severity: "medium" }))).toBe(false);
    expect(admits(f, v({ fixed: null }))).toBe(false);
    expect(admits({ min: "low", onlyFixable: false }, v({ severity: "unknown", fixed: null }))).toBe(false);
    expect(admits({ min: "all", onlyFixable: false }, v({ severity: "unknown", fixed: null }))).toBe(true);
  });

  it("classifies the issue level", () => {
    expect(issueLevel(v())).toBe("critical");
    expect(issueLevel(v({ fixed: null }))).toBe("warning");
    expect(issueLevel(v({ severity: "medium" }))).toBe("warning");
  });
});

describe("vulnerability list helpers", () => {
  it("counts per severity", () => {
    expect(countBySeverity([v(), v(), v({ severity: "unknown" })])).toEqual({ critical: 0, high: 2, medium: 0, low: 0, unknown: 1 });
  });

  it("searches id, CVE, packages and summary", () => {
    for (const q of ["cve-2024-1", "OPENSSL", "libssl", "overread", "dsa-1", ""]) expect(matchesQuery(v(), q)).toBe(true);
    expect(matchesQuery(v(), "curl")).toBe(false);
    expect(matchesQuery(v({ summary: null }), "overread")).toBe(false);
  });
});
