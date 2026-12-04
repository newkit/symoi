import { defineConfig, devices } from "@playwright/test";

declare const process: { env: Record<string, string | undefined> };

/**
 * End-to-end smoke tests against a RUNNING Symoi (scripts/run.sh or the
 * systemd service): read-only – they open pages, never start tasks.
 *   SYMO_E2E_URL   UI to test (default http://127.0.0.1:5173, the Vite dev server;
 *                  http://127.0.0.1:8080 for --release)
 * Screenshots of every test: test-results/ (also on success).
 */
export default defineConfig({
  testDir: "e2e",
  testMatch: "**/*.spec.ts",
  timeout: 30_000,
  retries: 0,
  workers: 2,
  reporter: [["list"]],
  use: {
    baseURL: process.env.SYMO_E2E_URL ?? "http://127.0.0.1:5173",
    screenshot: "on",
    trace: "retain-on-failure",
    viewport: { width: 1440, height: 1000 },
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 1000 } } }],
});
