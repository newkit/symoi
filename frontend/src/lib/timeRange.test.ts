import { describe, expect, it } from "vitest";
import { downsample, rangeInfo, sinceFor } from "./timeRange";

describe("timeRange", () => {
  it("computes since timestamps", () => {
    const now = Date.parse("2026-01-02T00:00:00Z");
    expect(sinceFor("24h", now)).toBe("2026-01-01T00:00:00.000Z");
    expect(sinceFor("1h", now)).toBe("2026-01-01T23:00:00.000Z");
    expect(rangeInfo("7d").seconds).toBe(604800);
  });
  it("downsamples by averaging buckets", () => {
    const pts = Array.from({ length: 10 }, (_, i) => ({ t: i, v: i as number | null }));
    const d = downsample(pts, 5);
    expect(d).toHaveLength(5);
    expect(d[0].v).toBe(0.5);
    expect(downsample(pts, 20)).toBe(pts);
    expect(downsample([{ t: 0, v: null }, { t: 1, v: null }], 1)[0].v).toBeNull();
  });
});
