// The one Node API vite.config.ts uses (the project has no @types/node).
declare module "node:child_process" {
  export function execSync(command: string, options?: { encoding: "utf8"; stdio?: unknown[] }): string;
}
