import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { request, type FullConfig } from "@playwright/test";

declare const process: { env: Record<string, string | undefined>; cwd(): string };

/** Accounts the tests use; created (or reset) on every run, deleted in global-teardown. */
export const E2E_USERS = { admin: "symoi-e2e-admin", viewer: "symoi-e2e-viewer" } as const;
export const AUTH_DIR = "e2e/.auth"; // outside test-results/, which Playwright empties

/**
 * Create the e2e accounts through the command line (scripts/user.sh set –
 * random passwords, no forced change) and save a logged-in browser state per
 * role. The passwords are passed on to the tests through a file.
 */
export default async function globalSetup(config: FullConfig) {
  const baseURL = config.projects[0].use.baseURL ?? "http://127.0.0.1:5173";
  mkdirSync(AUTH_DIR, { recursive: true });
  const passwords: Record<string, string> = {};
  for (const [role, name] of Object.entries(E2E_USERS)) {
    const pw = `e2e-${randomBytes(12).toString("hex")}`;
    execFileSync("../scripts/user.sh", ["set", name, role], { input: pw, stdio: ["pipe", "ignore", "inherit"] });
    passwords[role] = pw;
    const ctx = await request.newContext({ baseURL });
    const r = await ctx.post("/api/auth/login", { data: { username: name, password: pw } });
    if (!r.ok()) throw new Error(`login of ${name} failed: ${r.status()} ${await r.text()}`);
    await ctx.storageState({ path: `${AUTH_DIR}/${role}.json` });
    await ctx.dispose();
  }
  writeFileSync(`${AUTH_DIR}/passwords.json`, JSON.stringify(passwords), { mode: 0o600 });
}
