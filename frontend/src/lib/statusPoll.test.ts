import { describe, expect, it } from "vitest";
import { pollInterval } from "./statusPoll";

describe("pollInterval", () => {
  it("uses the base rate without faster requests", () => {
    expect(pollInterval(30_000, [])).toBe(30_000);
    expect(pollInterval(30_000, [60_000])).toBe(30_000);
  });
  it("follows the fastest requested rate", () => {
    expect(pollInterval(30_000, [15_000, 20_000])).toBe(15_000);
  });
  it("ignores non-positive requests", () => {
    expect(pollInterval(30_000, [0, -1])).toBe(30_000);
  });
});
