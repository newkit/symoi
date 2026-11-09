import { describe, expect, it } from "vitest";
import { faviconHref, faviconSvg, healthColors, healthLabel, overallHealth } from "./favicon";

describe("favicon", () => {
  it("derives the overall health", () => {
    expect(overallHealth(["green", "green"])).toBe("green");
    expect(overallHealth(["green", "yellow", "unknown"])).toBe("yellow");
    expect(overallHealth(["yellow", "red", "green"])).toBe("red");
    expect(overallHealth(["green", "unknown"])).toBe("green");
    expect(overallHealth(["unknown"])).toBeNull();
    expect(overallHealth([])).toBeNull();
  });

  it("draws the logo in the health color", () => {
    expect(faviconSvg(null)).toContain('fill="#2563eb"');
    expect(faviconSvg("green")).toContain('fill="#0ca30c"');
    expect(faviconSvg("red")).toContain('fill="#d03b3b"');
    const y = faviconSvg("yellow");
    expect(y).toContain('fill="#fab219"');
    expect(y).toContain('stroke="#3f2a00"');
    expect(faviconSvg("green")).toContain('stroke="#ffffff"');
    expect(faviconSvg("green")).toContain('rx="8"');
  });

  it("shares the colors with the sidebar logo", () => {
    expect(healthColors(null)).toEqual({ background: "#2563eb", foreground: "#ffffff" });
    expect(healthColors("yellow").foreground).toBe("#3f2a00");
    expect(faviconSvg("red")).toContain(`fill="${healthColors("red").background}"`);
    expect(healthLabel("red")).toMatch(/critical/);
    expect(healthLabel(null)).toBe("SymoAI");
  });

  it("encodes a data URL", () => {
    const href = faviconHref("red");
    expect(href.startsWith("data:image/svg+xml,")).toBe(true);
    expect(decodeURIComponent(href.slice("data:image/svg+xml,".length))).toBe(faviconSvg("red"));
  });
});
