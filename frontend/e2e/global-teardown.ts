import { execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { AUTH_DIR } from "./global-setup";

/** Remove every e2e account (also ones left by a failed test) and the saved sessions. */
export default async function globalTeardown() {
  const list = execFileSync("../scripts/user.sh", ["list"], { encoding: "utf8" });
  for (const name of list.split("\n").map((l) => l.split("\t")[0]).filter((n) => n.startsWith("symoi-e2e-"))) {
    try {
      execFileSync("../scripts/user.sh", ["delete", name], { stdio: ["ignore", "ignore", "inherit"] });
    } catch {
      // already gone
    }
  }
  rmSync(AUTH_DIR, { recursive: true, force: true });
}
