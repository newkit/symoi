import { describe, expect, it } from "vitest";
import type { CliPort } from "../api/types";
import { modelLabel, okSummary, portCountsCli, portState } from "./hardware";

const port = (status: string): CliPort => ({ port: "Ethernet1/1", name: "", status, vlan: "1", duplex: "full", speed: "1000" });

describe("switch hardware helpers", () => {
  it("summarizes sensors", () => {
    expect(okSummary([])).toBeNull();
    expect(okSummary([{ ok: true }, { ok: true }])).toEqual({ text: "2 / 2 OK", ok: true });
    expect(okSummary([{ ok: true }, { ok: false }])).toEqual({ text: "1 / 2 OK", ok: false });
  });

  it("classifies CNOS port states (truncated column)", () => {
    expect(portState(port("connected"))).toBe("up");
    expect(portState(port("notconnec"))).toBe("down");
    expect(portState(port("disabled"))).toBe("disabled");
    expect(portState(port("err-disabl"))).toBe("error");
    expect(portCountsCli([port("connected"), port("connected"), port("notconnec"), port("disabled")])).toEqual({ up: 2, down: 1, disabled: 1, error: 0 });
  });

  it("labels the model", () => {
    expect(modelLabel({ model: "NE0152T", description: "48x1GE + 4x10GE" })).toBe("NE0152T (48x1GE + 4x10GE)");
    expect(modelLabel({ model: "NE0152T", description: null })).toBe("NE0152T");
    expect(modelLabel({ model: null, description: "x" })).toBeNull();
  });
});
