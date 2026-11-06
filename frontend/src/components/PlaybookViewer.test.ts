import { describe, expect, it } from "vitest";
import { playbookLineClass } from "./PlaybookViewer";

describe("playbookLineClass", () => {
  it("marks comments and the document start", () => {
    expect(playbookLineClass("# Health: CPU load")).toBe("comment");
    expect(playbookLineClass("    # indented comment")).toBe("comment");
    expect(playbookLineClass("---")).toBe("comment");
  });
  it("marks play and task names", () => {
    expect(playbookLineClass("- name: Collect CPU load")).toBe("name");
    expect(playbookLineClass("    - name: Read /proc/loadavg")).toBe("name");
  });
  it("leaves everything else plain", () => {
    expect(playbookLineClass("  hosts: all")).toBe("plain");
    expect(playbookLineClass("      register: loadavg")).toBe("plain");
    expect(playbookLineClass("")).toBe("plain");
  });
});
