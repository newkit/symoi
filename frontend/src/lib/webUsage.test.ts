import { describe, expect, it } from "vitest";
import { requestRate } from "./webUsage";

describe("web server usage", () => {
  it("formats the request rate", () => {
    expect(requestRate(120, 3540)).toBe("2.0/min");
    expect(requestRate(10, 3600)).toBe("10.0/h");
    expect(requestRate(5, null)).toBeNull();
    expect(requestRate(5, 0)).toBeNull();
  });
});
