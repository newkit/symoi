import { describe, expect, it } from "vitest";
import { CUSTOM_PLAYBOOK_EXAMPLE, sameText } from "./playbooks";

describe("playbook helpers", () => {
  it("compares ignoring line endings and trailing whitespace", () => {
    expect(sameText("- hosts: all\n  tasks: []\n", "- hosts: all  \r\n  tasks: []\n\n")).toBe(true);
    expect(sameText("- hosts: all\n", "- hosts: web\n")).toBe(false);
    expect(sameText("  a\n", "a\n")).toBe(true); // outer whitespace of the whole text
    expect(sameText("a\n  b", "a\nb")).toBe(false); // indentation matters
  });
  it("example writes the result file", () => {
    expect(CUSTOM_PLAYBOOK_EXAMPLE).toContain("{{ output_file }}");
    expect(CUSTOM_PLAYBOOK_EXAMPLE).toContain("delegate_to: localhost");
  });
});
