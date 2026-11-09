/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import pkg from "./package.json";

// vite.config.ts runs in Node; only the env lookup below is needed from it
declare const process: { env: Record<string, string | undefined> };
const backend = process.env.SYMO_BACKEND_URL ?? "http://localhost:8080";
// frontend.allowed_hosts in config.yaml: comma-separated host names, "all" = any
const allowed = (process.env.SYMO_FRONTEND_ALLOWED_HOSTS ?? "").trim();
const allowedHosts: true | string[] | undefined =
  allowed === "all" ? true : allowed ? allowed.split(",").map((h) => h.trim()).filter(Boolean) : undefined;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  server: {
    allowedHosts,
    proxy: {
      "/api": backend,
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
