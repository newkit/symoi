import { describe, expect, it } from "vitest";
import type { Mute } from "../api/types";
import { findMute, muteCategoryLabel, muteDurationLabel, muteLabel, mutedUntilLabel, splitDuration } from "./mute";

const mute = (id: number, category: Mute["category"], muted_until: string | null = null, subject = ""): Mute => ({
  id, server_id: 1, category, subject, muted_until, reason: "", created_at: "2026-01-01T00:00:00Z",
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

  it("mutes one entry without affecting the others of the category", () => {
    // rhvnode03: backup and data storage both full, only the backup one muted
    const backup = mute(3, "disk", null, "/backup");
    expect(findMute([backup], "disk", "/backup")).toBe(backup);
    expect(findMute([backup], "disk", "/data")).toBeUndefined();
    expect(findMute([backup], "disk", null)).toBeUndefined();
    // a whole-category mute covers every entry; the entry's own mute wins
    const disk = mute(2, "disk");
    expect(findMute([disk], "disk", "/data")).toBe(disk);
    expect(findMute([disk, backup], "disk", "/backup")).toBe(backup);
    expect(findMute([mute(1, "*")], "disk", "/data")?.id).toBe(1);
  });

  it("labels mutes with their entry", () => {
    expect(muteLabel({ category: "disk", subject: "/backup" })).toBe("disk /backup");
    expect(muteLabel({ category: "proxmox", subject: "" })).toBe("proxmox");
    expect(muteLabel({ category: "*" })).toBe("all alarms");
  });

  it("formats labels", () => {
    expect(muteCategoryLabel("*")).toBe("all alarms");
    expect(muteCategoryLabel("io_pressure")).toBe("io pressure");
    expect(mutedUntilLabel({ muted_until: null })).toBe("indefinitely");
    expect(mutedUntilLabel({ muted_until: "2026-01-01T00:00:00Z" })).toMatch(/^until /);
  });
});
