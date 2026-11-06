import { describe, expect, it } from "vitest";
import { filterFindings, findingsByLine, numberedLines } from "./logs";
import type { LogFinding } from "../api/types";

const f: LogFinding[] = [
  { line_no: 2, severity: "warning", line: "w" },
  { line_no: 2, severity: "error", line: "e" },
  { line_no: 5, severity: "warning", line: "w2" },
];

describe("log helpers", () => {
  it("maps findings by line with error precedence", () => {
    const m = findingsByLine(f);
    expect(m.get(2)).toBe("error");
    expect(m.get(5)).toBe("warning");
    expect(m.has(1)).toBe(false);
  });
  it("filters by severity", () => {
    expect(filterFindings(f, "all")).toHaveLength(3);
    expect(filterFindings(f, "error")).toHaveLength(1);
    expect(filterFindings(f, "warning")).toHaveLength(2);
  });
  it("numbers lines from 1 and drops trailing newline", () => {
    expect(numberedLines("a\r\nb\n")).toEqual([
      { no: 1, text: "a" },
      { no: 2, text: "b" },
    ]);
    expect(numberedLines("")).toEqual([]);
  });
});
