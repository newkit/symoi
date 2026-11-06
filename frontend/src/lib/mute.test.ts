import { describe, expect, it } from "vitest";
import type { Mute } from "../api/types";
import { findMute, muteCategoryLabel, muteDurationLabel, mutedUntilLabel, splitDuration } from "./mute";

const mute = (id: number, category: Mute["category"], muted_until: string | null = null): Mute => ({
  id, server_id: 1, category, muted_until, reason: "", created_at: "2026-01-01T00:00:00Z",
});

describe("mute helpers", () => {
  it("labels the default durations", () => {
    expect([300, 86400, 604800, 0].map(muteDurationLabel)).toEqual(["5 minutes", "1 day", "1 week", "Indefinitely"]);
    expect(muteDurationLabel(60)).toBe("1 minute");
    expect(muteDurationLabel(7200)).toBe("2 hours");
    expect(muteDurationLabel(90)).toBe("2 minutes");
  });

  it("splits durations into the largest exact unit", () => {
    expect(splitDuration(1209600)).toEqual({ value: 2, unit: "weeks" });
    expect(splitDuration(259200)).toEqual({ value: 3, unit: "days" });
    expect(splitDuration(5400)).toEqual({ value: 90, unit: "minutes" });
  });

  it("prefers a category mute over the all-alarms mute", () => {
    const all = mute(1, "*");
    const disk = mute(2, "disk");
    expect(findMute([all, disk], "disk")).toBe(disk);
    expect(findMute([all, disk], "cpu")).toBe(all);
    expect(findMute([disk], "cpu")).toBeUndefined();
  });

  it("formats labels", () => {
    expect(muteCategoryLabel("*")).toBe("all alarms");
    expect(muteCategoryLabel("io_pressure")).toBe("io pressure");
    expect(mutedUntilLabel({ muted_until: null })).toBe("indefinitely");
    expect(mutedUntilLabel({ muted_until: "2026-01-01T00:00:00Z" })).toMatch(/^until /);
  });
});
