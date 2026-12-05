import { describe, expect, it } from "vitest";
import { consoleAvailable, consoleWsUrl, endMessage, moshUnavailable, parseServerMessage, resizeMessage } from "./console";

describe("console helpers", () => {
  it("builds the WebSocket URL like the page", () => {
    const o = { mode: "ssh" as const, root: false, cols: 120, rows: 40 };
    expect(consoleWsUrl({ protocol: "http:", host: "localhost:5173" }, 7, o)).toBe("ws://localhost:5173/api/console/7/ws?mode=ssh&root=false&cols=120&rows=40");
    expect(consoleWsUrl({ protocol: "https:", host: "symoi.lan" }, 7, { ...o, mode: "mosh", root: true })).toMatch(/^wss:\/\/symoi\.lan\/api\/console\/7\/ws\?mode=mosh&root=true/);
  });

  it("parses control messages", () => {
    expect(parseServerMessage('{"type":"exit","code":0}')).toEqual({ type: "exit", code: 0 });
    expect(parseServerMessage('{"type":"exit","code":null}')).toEqual({ type: "exit", code: null });
    expect(parseServerMessage('{"type":"error","message":"boom"}')).toEqual({ type: "error", message: "boom" });
    expect(parseServerMessage('{"type":"other"}')).toBeNull();
    expect(parseServerMessage("garbage")).toBeNull();
  });

  it("explains when mosh is unavailable", () => {
    expect(moshUnavailable({ mosh_local: false, mosh_remote: true })).toMatch(/Symoi host/);
    expect(moshUnavailable({ mosh_local: true, mosh_remote: false })).toMatch(/server/);
    expect(moshUnavailable({ mosh_local: true, mosh_remote: null })).toBeNull();
    expect(moshUnavailable({ mosh_local: true, mosh_remote: true })).toBeNull();
    expect(moshUnavailable({ mosh_local: true, mosh_remote: true, switch: true })).toMatch(/switches only offer plain ssh/);
  });

  it("offers a console on servers and on switches with SSH", () => {
    expect(consoleAvailable({ device_type: "server", capabilities: null })).toBe(true);
    expect(consoleAvailable({ device_type: "switch", capabilities: ["switch", "snmp"] })).toBe(false);
    expect(consoleAvailable({ device_type: "switch", capabilities: ["switch", "ssh"] })).toBe(true);
  });

  it("formats resize and end messages", () => {
    expect(JSON.parse(resizeMessage(80, 24))).toEqual({ type: "resize", cols: 80, rows: 24 });
    expect(endMessage({ type: "exit", code: 3 }, 1000)).toContain("exit code 3");
    expect(endMessage({ type: "error", message: "idle" }, 1000)).toContain("idle");
    expect(endMessage(null, 1006)).toContain("(1006)");
    expect(endMessage(null, 1000)).not.toContain("(");
  });
});
