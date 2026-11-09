import { formatNumber } from "./format";

/** Requests per time unit over the analyzed period, e.g. "12.3/min" (or "/h" when quiet). */
export function requestRate(requests: number, periodSeconds: number | null): string | null {
  if (!periodSeconds || periodSeconds <= 0) return null;
  const perMin = (requests * 60) / periodSeconds;
  if (perMin >= 1) return `${formatNumber(perMin, 1)}/min`;
  return `${formatNumber(perMin * 60, 1)}/h`;
}
