import type { SmartDisk } from "../api/types";

export type Level = "critical" | "warning";
export interface DiskProblem { level: Level; text: string }

/**
 * Findings of one disk, the same rules as the backend's status evaluation
 * (status.rs, disk health): shown in the Disk health tab.
 */
export function diskProblems(d: SmartDisk, tempWarn: number, tempCrit: number): DiskProblem[] {
  const out: DiskProblem[] = [];
  const crit = (text: string) => out.push({ level: "critical", text });
  const warn = (text: string) => out.push({ level: "warning", text });
  if (d.passed === false) crit("SMART health check failed");
  if (d.nvme_critical_warning) crit(`NVMe critical warning 0x${d.nvme_critical_warning.toString(16).padStart(2, "0")}`);
  if (d.pending) crit(`${d.pending} pending sector(s)`);
  if (d.offline_uncorrectable) crit(`${d.offline_uncorrectable} uncorrectable sector(s)`);
  if (d.available_spare != null && d.available_spare_threshold && d.available_spare <= d.available_spare_threshold)
    crit(`spare ${d.available_spare}% ≤ threshold ${d.available_spare_threshold}%`);
  if (d.percentage_used != null && d.percentage_used >= 100) crit(`${d.percentage_used}% of the rated endurance used`);
  else if (d.percentage_used != null && d.percentage_used >= 90) warn(`${d.percentage_used}% of the rated endurance used`);
  if (d.reallocated) warn(`${d.reallocated} reallocated sector(s)`);
  if (d.media_errors) warn(`${d.media_errors} media error(s)`);
  if (d.grown_defects) warn(`${d.grown_defects} grown defect(s)`);
  if (d.crc_errors) warn(`${d.crc_errors} interface CRC error(s) – check the cable`);
  if (d.temperature_c != null && d.temperature_c >= tempCrit) crit(`temperature ${d.temperature_c} °C`);
  else if (d.temperature_c != null && d.temperature_c >= tempWarn) warn(`temperature ${d.temperature_c} °C`);
  return out;
}
