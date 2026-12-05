import type { Settings } from "../api/types";
import { api } from "../api/client";
import { useAsync } from "./useAsync";

/** Documented defaults (docs/API.md); used as fallback until /api/settings has loaded. */
export const DEFAULT_SETTINGS: Settings = {
  default_interval_seconds: 600,
  stale_after_seconds: 1800,
  retention_days: 30,
  mac_retention_days: 90,
  cpu_load_warn: 1.0,
  cpu_load_crit: 2.0,
  memory_warn: 85,
  memory_crit: 95,
  disk_warn: 80,
  disk_crit: 90,
  io_pressure_warn: 10,
  io_pressure_crit: 25,
  disk_io_warn: 80,
  disk_io_crit: 95,
  net_util_warn: 80,
  net_util_crit: 95,
  timezone: "",
  mute_durations_seconds: [300, 86400, 604800, 0],
  vuln_min_severity: "high",
  vuln_only_fixable: true,
};

/** Settings for threshold display; falls back to defaults on error. */
export function useThresholds(): Settings {
  const s = useAsync(() => api.getSettings(), []);
  return s.data ?? DEFAULT_SETTINGS;
}
