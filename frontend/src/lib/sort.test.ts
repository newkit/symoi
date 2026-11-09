import { describe, expect, it } from "vitest";
import { compareValues, nextSort, sortRows } from "./sort";

describe("table sorting", () => {
  it("compares naturally and keeps missing values last", () => {
    expect(["sda10", "sda2", "nvme0n1"].sort((a, b) => compareValues(a, b, "asc"))).toEqual(["nvme0n1", "sda2", "sda10"]);
    expect([3, null, 1, undefined, 2].sort((a, b) => compareValues(a, b, "asc"))).toEqual([1, 2, 3, null, undefined]);
    expect([3, null, 1, 2].sort((a, b) => compareValues(a, b, "desc"))).toEqual([3, 2, 1, null]);
    expect(compareValues(false, true, "asc")).toBeLessThan(0);
    expect(compareValues("ABC", "abc", "asc")).toBe(0);
  });

  it("sorts rows by column, stable for ties", () => {
    const rows = [
      { name: "b", pct: 50 },
      { name: "a", pct: 90 },
      { name: "c", pct: 50 },
    ];
    const cols = { name: (r: (typeof rows)[0]) => r.name, pct: (r: (typeof rows)[0]) => r.pct };
    expect(sortRows(rows, cols, { key: "name", dir: "asc" }).map((r) => r.name)).toEqual(["a", "b", "c"]);
    expect(sortRows(rows, cols, { key: "pct", dir: "desc" }).map((r) => r.name)).toEqual(["a", "b", "c"]);
    expect(sortRows(rows, cols, { key: "pct", dir: "asc" }).map((r) => r.name)).toEqual(["b", "c", "a"]);
    expect(rows[0].name).toBe("b"); // input untouched
  });

  it("toggles direction on the same column", () => {
    expect(nextSort({ key: "name", dir: "asc" }, "name")).toEqual({ key: "name", dir: "desc" });
    expect(nextSort({ key: "name", dir: "desc" }, "pct", "desc")).toEqual({ key: "pct", dir: "desc" });
  });
});
