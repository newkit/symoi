import { describe, expect, it } from "vitest";
import type { SmartDisk } from "../api/types";
import { diskProblems } from "./diskHealth";

const disk = (extra: Partial<SmartDisk> = {}): SmartDisk => ({
  name: "/dev/sda", device_type: "sat", protocol: "ATA", model: "M", serial: null, capacity_bytes: null, smart_available: true, passed: true,
  temperature_c: 35, power_on_hours: 1, reallocated: 0, pending: 0, offline_uncorrectable: 0, crc_errors: 0,
  nvme_critical_warning: null, percentage_used: null, available_spare: null, available_spare_threshold: null,
  media_errors: null, grown_defects: null, error: null, ...extra,
});

describe("diskProblems", () => {
  it("is empty for a healthy disk and for disks without SMART", () => {
    expect(diskProblems(disk(), 55, 65)).toEqual([]);
    expect(diskProblems(disk({ smart_available: false, passed: null, temperature_c: null }), 55, 65)).toEqual([]);
  });
  it("classifies like the backend", () => {
    const levels = (d: Partial<SmartDisk>) => diskProblems(disk(d), 55, 65).map((p) => p.level);
    expect(levels({ passed: false })).toEqual(["critical"]);
    expect(levels({ pending: 2, reallocated: 8 })).toEqual(["critical", "warning"]);
    expect(levels({ temperature_c: 58 })).toEqual(["warning"]);
    expect(levels({ temperature_c: 70 })).toEqual(["critical"]);
    expect(levels({ nvme_critical_warning: 4 })).toEqual(["critical"]);
    expect(levels({ percentage_used: 93 })).toEqual(["warning"]);
    expect(levels({ percentage_used: 100 })).toEqual(["critical"]);
    expect(levels({ available_spare: 5, available_spare_threshold: 10 })).toEqual(["critical"]);
    expect(levels({ crc_errors: 3 })).toEqual(["warning"]);
  });
  it("formats the NVMe warning bits as hex", () => {
    expect(diskProblems(disk({ nvme_critical_warning: 4 }), 55, 65)[0].text).toBe("NVMe critical warning 0x04");
  });
});
