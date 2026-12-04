import { defineConfig, devices } from "@playwright/test";

declare const process: { env: Record<string, string | undefined> };

/**
 * End-to-end smoke tests against a RUNNING Symoi (scripts/run.sh or the
 * systemd service): they open pages and never start tasks. global-setup
 * creates the accounts symoi-e2e-admin / symoi-e2e-viewer with
 * scripts/user.sh (random passwords) and global-teardown deletes them again;
 * the tests run logged in as the admin unless a test says otherwise.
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
  globalSetup: "./e2e/global-setup.ts",
  globalTeardown: "./e2e/global-teardown.ts",
  use: {
    storageState: "e2e/.auth/admin.json",
    baseURL: process.env.SYMO_E2E_URL ?? "http://127.0.0.1:5173",
    screenshot: "on",
    trace: "retain-on-failure",
    viewport: { width: 1440, height: 1000 },
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 1000 } } }],
});
