/** Compare dotted versions numerically ("0.0.9" < "0.0.10"); -1 / 0 / 1. */
export function compareVersions(a: string, b: string): number {
  const pa = a.split(/[.+-]/).map((x) => parseInt(x, 10) || 0);
  const pb = b.split(/[.+-]/).map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0) return d < 0 ? -1 : 1;
  }
  return 0;
}

/**
 * The backend runs an older build than the UI – typical in dev mode after a
 * `git pull`: Vite serves the new UI at once, the backend keeps running until
 * it is restarted, so new features answer "no such API endpoint".
 */
export function backendOutdated(uiVersion: string, apiVersion: string | undefined): boolean {
  return apiVersion !== undefined && compareVersions(apiVersion, uiVersion) < 0;
}

export const RESTART_HINT = "restart it: scripts/run.sh stop && scripts/run.sh start (or make stop / make run)";

/** Error text for an unknown API endpoint (404 from the backend). */
export function unknownEndpointMessage(path: string): string {
  return `The backend does not know ${path} – it is probably outdated, ${RESTART_HINT}`;
}
