import type { Mute, MuteCategory } from "../api/types";
import { formatDateTime } from "./format";

export const MUTE_ALL = "*";

export type DurationUnit = "minutes" | "hours" | "days" | "weeks";
export const UNIT_SECONDS: Record<DurationUnit, number> = { minutes: 60, hours: 3600, days: 86400, weeks: 604800 };
const UNITS_DESC: DurationUnit[] = ["weeks", "days", "hours", "minutes"];

/** Split seconds into the largest unit that represents it exactly (for editing). */
export function splitDuration(seconds: number): { value: number; unit: DurationUnit } {
  for (const unit of UNITS_DESC) {
    if (seconds > 0 && seconds % UNIT_SECONDS[unit] === 0) return { value: seconds / UNIT_SECONDS[unit], unit };
  }
  return { value: Math.max(1, Math.round(seconds / 60)), unit: "minutes" };
}

/** Human label for a mute duration: 0 → "Indefinitely", 300 → "5 minutes", 86400 → "1 day". */
export function muteDurationLabel(seconds: number): string {
  if (seconds === 0) return "Indefinitely";
  const { value, unit } = splitDuration(seconds);
  const singular = unit.slice(0, -1);
  return `${value} ${value === 1 ? singular : unit}`;
}

/**
 * Mute affecting an issue: the one of exactly its entry (subject) first, then
 * the whole category, then "all alarms". A mute of one entry never affects
 * another entry of the same category (e.g. two full filesystems).
 */
export function findMute(mutes: Mute[], category: MuteCategory, subject?: string | null): Mute | undefined {
  const sub = (m: Mute) => m.subject ?? "";
  return (
    (subject ? mutes.find((m) => m.category === category && sub(m) === subject) : undefined) ??
    mutes.find((m) => m.category === category && sub(m) === "") ??
    mutes.find((m) => m.category === MUTE_ALL)
  );
}

export function muteCategoryLabel(category: MuteCategory): string {
  return category === MUTE_ALL ? "all alarms" : category.replace("_", " ");
}

/** Label of a mute or of what a mute would cover: "disk /backup", "disk" (whole category), "all alarms". */
export function muteLabel(m: { category: MuteCategory; subject?: string | null }): string {
  const c = muteCategoryLabel(m.category);
  return m.subject ? `${c} ${m.subject}` : c;
}

export function mutedUntilLabel(m: Pick<Mute, "muted_until">): string {
  return m.muted_until === null ? "indefinitely" : `until ${formatDateTime(m.muted_until)}`;
}
