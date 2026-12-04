/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { execSync } from "node:child_process";
import pkg from "./package.json";

// vite.config.ts runs in Node; only the env lookup below is needed from it
declare const process: { env: Record<string, string | undefined> };
// git commit of the UI build: SYMO_GIT_COMMIT (container builds without .git,
// set by scripts/run.sh) or `git rev-parse`; "" when unknown
function gitCommit(): string {
  const env = process.env.SYMO_GIT_COMMIT?.trim();
  if (env) return env;
  try {
    return execSync("git rev-parse --short=7 HEAD", { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return "";
  }
}
const backend = process.env.SYMO_BACKEND_URL ?? "http://localhost:8080";
// frontend.allowed_hosts in config.yaml: comma-separated host names, "all" = any
const allowed = (process.env.SYMO_FRONTEND_ALLOWED_HOSTS ?? "").trim();
const allowedHosts: true | string[] | undefined =
  allowed === "all" ? true : allowed ? allowed.split(",").map((h) => h.trim()).filter(Boolean) : undefined;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
    __APP_COMMIT__: JSON.stringify(gitCommit()),
  },
  server: {
    allowedHosts,
    proxy: {
      // xfwd: the backend sees the browser address (login backoff, audit log)
      "/api": { target: backend, xfwd: true, ws: true },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts", "tests/**/*.test.ts"],
  },
});
