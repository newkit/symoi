import { describe, expect, it } from "vitest";
import { formatBytes, formatDuration, formatKb, formatMs, formatPercent, niceCeil, niceTicks, relativeTime } from "./format";

describe("formatBytes / formatKb", () => {
  it("formats bytes with 1024 units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 kB");
    expect(formatBytes(1024 * 1024 * 5)).toBe("5.0 MB");
    expect(formatBytes(1024 ** 3 * 250)).toBe("250 GB");
  });
  it("formats kB values", () => {
    expect(formatKb(1024)).toBe("1.0 MB");
    expect(formatKb(16_000_000)).toBe("15.3 GB");
  });
  it("handles missing values", () => {
    expect(formatBytes(null)).toBe("–");
    expect(formatKb(undefined)).toBe("–");
    expect(formatKb(NaN)).toBe("–");
  });
});

describe("formatDuration / formatMs", () => {
  it("formats seconds", () => {
    expect(formatDuration(45)).toBe("45s");
    expect(formatDuration(600)).toBe("10m");
    expect(formatDuration(200)).toBe("3m 20s");
    expect(formatDuration(7500)).toBe("2h 5m");
    expect(formatDuration(86400 * 4 + 3600 * 3)).toBe("4d 3h");
  });
  it("formats milliseconds", () => {
    expect(formatMs(850)).toBe("850 ms");
    expect(formatMs(12_345)).toBe("12.3 s");
    expect(formatMs(125_000)).toBe("2m 5s");
    expect(formatMs(null)).toBe("–");
  });
});

describe("relativeTime", () => {
  const now = Date.parse("2026-01-01T12:00:00Z");
  it("formats past times", () => {
    expect(relativeTime("2026-01-01T11:59:58Z", now)).toBe("just now");
    expect(relativeTime("2026-01-01T11:59:30Z", now)).toBe("30 s ago");
    expect(relativeTime("2026-01-01T11:55:00Z", now)).toBe("5 min ago");
    expect(relativeTime("2026-01-01T09:00:00Z", now)).toBe("3 h ago");
    expect(relativeTime("2025-12-29T12:00:00Z", now)).toBe("3 d ago");
  });
  it("formats future and missing", () => {
    expect(relativeTime("2026-01-01T12:10:00Z", now)).toBe("in 10 min");
    expect(relativeTime(null, now)).toBe("never");
    expect(relativeTime("garbage", now)).toBe("–");
  });
});

describe("formatPercent / nice axis", () => {
  it("formats percent", () => {
    expect(formatPercent(42.123)).toBe("42.1%");
    expect(formatPercent(null)).toBe("–");
  });
  it("rounds to nice numbers", () => {
    expect(niceCeil(0.7)).toBe(1);
    expect(niceCeil(87)).toBe(100);
    expect(niceCeil(2.2)).toBe(2.5);
    expect(niceTicks(87, 4)).toEqual([0, 25, 50, 75, 100]);
  });
});
