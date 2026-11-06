import { describe, expect, it } from "vitest";
import { issueStatus, levelToStatus, metricLevel, runStatusStyle, statusRank, statusStyle, worstIssueStatus } from "./status";

describe("statusStyle", () => {
  it("maps each color to a label and dot class", () => {
    expect(statusStyle("green").label).toBe("Healthy");
    expect(statusStyle("green").dot).toContain("status-good");
    expect(statusStyle("yellow").dot).toContain("status-warning");
    expect(statusStyle("red").dot).toContain("status-critical");
    expect(statusStyle("unknown").label).toBe("Unknown");
  });
  it("falls back to unknown", () => {
    expect(statusStyle("purple").label).toBe("Unknown");
    expect(statusStyle(null).label).toBe("Unknown");
  });
  it("ranks worst first", () => {
    const sorted = (["green", "unknown", "red", "yellow"] as const).slice().sort((a, b) => statusRank(a) - statusRank(b));
    expect(sorted).toEqual(["red", "yellow", "unknown", "green"]);
  });
});

describe("metricLevel", () => {
  it("classifies against thresholds", () => {
    expect(metricLevel(50, 80, 90)).toBe("ok");
    expect(metricLevel(80, 80, 90)).toBe("warn");
    expect(metricLevel(95, 80, 90)).toBe("crit");
    expect(metricLevel(null, 80, 90)).toBe("none");
  });
  it("maps levels to status colors", () => {
    expect(levelToStatus("crit")).toBe("red");
    expect(levelToStatus("warn")).toBe("yellow");
    expect(levelToStatus("ok")).toBe("green");
    expect(levelToStatus("none")).toBe("unknown");
  });
});

describe("issues and runs", () => {
  it("derives worst status from issues", () => {
    expect(worstIssueStatus([])).toBe("green");
    expect(worstIssueStatus([{ severity: "warning", category: "updates", message: "x", muted: false }])).toBe("yellow");
    expect(
      worstIssueStatus([
        { severity: "warning", category: "updates", message: "x", muted: false },
        { severity: "critical", category: "contact", message: "y", muted: false },
      ]),
    ).toBe("red");
    expect(issueStatus({ severity: "critical", category: "disk", message: "", muted: false })).toBe("red");
    expect(
      worstIssueStatus([
        { severity: "critical", category: "disk", message: "", muted: true },
        { severity: "warning", category: "updates", message: "", muted: false },
      ]),
    ).toBe("yellow");
    expect(worstIssueStatus([{ severity: "critical", category: "disk", message: "", muted: true }])).toBe("green");
  });
  it("labels run statuses", () => {
    expect(runStatusStyle("success").label).toBe("Success");
    expect(runStatusStyle("failed").label).toBe("Failed");
    expect(runStatusStyle("running").label).toBe("Running");
  });
});
