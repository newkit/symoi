import { describe, expect, it } from "vitest";
import { backendOutdated, compareVersions, unknownEndpointMessage, versionLabel } from "./versionCheck";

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

describe("versionLabel", () => {
  it("shows version and commit once for the same build", () => {
    expect(versionLabel({ version: "0.0.31", commit: "abc1234" }, { version: "0.0.31", commit: "abc1234" }).text).toBe("v0.0.31 · abc1234");
  });
  it("shows both builds when the commits differ", () => {
    const l = versionLabel({ version: "0.0.31", commit: "abc1234" }, { version: "0.0.31", commit: "def5678" });
    expect(l.text).toBe("UI v0.0.31 · abc1234 · API v0.0.31 · def5678");
    expect(l.title).toBe("Frontend v0.0.31 · abc1234, backend v0.0.31 · def5678");
  });
  it("treats an unknown commit as no difference", () => {
    expect(versionLabel({ version: "0.0.31", commit: "" }, { version: "0.0.31", commit: "abc1234" }).text).toBe("v0.0.31 · abc1234");
    expect(versionLabel({ version: "0.0.31", commit: "abc1234" }, { version: "0.0.31", commit: null }).text).toBe("v0.0.31 · abc1234");
    expect(versionLabel({ version: "0.0.31" }, { version: "0.0.31" }).text).toBe("v0.0.31");
  });
  it("shows only the UI while the backend is loading", () => {
    expect(versionLabel({ version: "0.0.31", commit: "abc1234" }, undefined).text).toBe("UI v0.0.31 · abc1234");
  });
});
