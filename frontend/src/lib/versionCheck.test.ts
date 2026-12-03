import { describe, expect, it } from "vitest";
import { backendOutdated, compareVersions, unknownEndpointMessage } from "./versionCheck";

describe("backend version check", () => {
  it("compares versions numerically", () => {
    expect(compareVersions("0.0.9", "0.0.10")).toBe(-1);
    expect(compareVersions("0.0.28", "0.0.28")).toBe(0);
    expect(compareVersions("0.1.0", "0.0.99")).toBe(1);
    expect(compareVersions("1.0", "1.0.0")).toBe(0);
  });

  it("detects an outdated backend (the 0.0.27 backend / 0.0.28 UI case)", () => {
    expect(backendOutdated("0.0.28", "0.0.27")).toBe(true);
    expect(backendOutdated("0.0.28", "0.0.28")).toBe(false);
    expect(backendOutdated("0.0.28", "0.0.29")).toBe(false); // newer backend: old cached UI, harmless
    expect(backendOutdated("0.0.28", undefined)).toBe(false); // not loaded yet
  });

  it("explains unknown endpoints", () => {
    expect(unknownEndpointMessage("/config/export")).toContain("/config/export");
    expect(unknownEndpointMessage("/x")).toContain("scripts/run.sh stop");
  });
});
