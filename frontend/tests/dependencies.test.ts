import { describe, expect, it } from "vitest";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

// Every package the app imports must be declared in package.json and
// installed in node_modules. Regression (0.0.23): CodeMirror was added, an
// existing checkout kept its old node_modules and Vite failed with
// "Failed to resolve import "@codemirror/state"" (scripts/lib/node.sh now
// reinstalls when package-lock.json changes).

const ROOT = join(__dirname, "..");  // frontend/
const SRC = join(ROOT, "src");

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return sourceFiles(p);
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [p] : [];
  });
}

/** Bare import specifiers (packages) of a source file: static, dynamic and side-effect imports. */
export function importedPackages(code: string): string[] {
  const specs = [
    ...code.matchAll(/^\s*import\s+(?:type\s+)?[^'"]*?from\s+["']([^"']+)["']/gm),
    ...code.matchAll(/^\s*import\s+["']([^"']+)["']/gm),
    ...code.matchAll(/^\s*export\s+[^'"]*?from\s+["']([^"']+)["']/gm),
    ...code.matchAll(/\bimport\(\s*["']([^"']+)["']\s*\)/g),
  ].map((m) => m[1]);
  return specs
    .filter((s) => !s.startsWith(".") && !s.startsWith("/") && !s.startsWith("node:") && !s.startsWith("virtual:"))
    .map((s) => (s.startsWith("@") ? s.split("/").slice(0, 2).join("/") : s.split("/")[0]));
}

describe("frontend dependencies", () => {
  const pkg = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")) as { dependencies?: Record<string, string>; devDependencies?: Record<string, string> };
  const declared = new Set([...Object.keys(pkg.dependencies ?? {}), ...Object.keys(pkg.devDependencies ?? {})]);
  const used = new Map<string, string>(); // package -> first file using it
  for (const f of sourceFiles(SRC)) {
    for (const p of importedPackages(readFileSync(f, "utf8"))) if (!used.has(p)) used.set(p, relative(ROOT, f));
  }

  it("finds the imports (sanity check)", () => {
    expect(used.has("react")).toBe(true);
    expect(used.has("@codemirror/state")).toBe(true);
    expect(importedPackages(`import a from "@scope/pkg/sub";\nimport "side-effect";\nconst x = import("lazy-pkg");\nimport y from "./local";`)).toEqual(["@scope/pkg", "side-effect", "lazy-pkg"]);
  });

  it("declares every imported package in package.json", () => {
    const missing = [...used].filter(([p]) => !declared.has(p)).map(([p, f]) => `${p} (imported in ${f})`);
    expect(missing, "add them with npm install <package>").toEqual([]);
  });

  it("has every imported package installed (run npm ci, or scripts/run.sh / make test which do it)", () => {
    const notInstalled = [...used.keys()].filter((p) => !existsSync(join(ROOT, "node_modules", p, "package.json")));
    expect(notInstalled, "node_modules is outdated – run `npm ci` in frontend/").toEqual([]);
  });
});
