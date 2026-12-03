import { describe, expect, it } from "vitest";
import { placeMenu } from "./popover";

const vp = { width: 1200, height: 800 };
const menu = { width: 320, height: 400 };
const button = (top: number, right = 1000) => ({ top, bottom: top + 30, left: right - 100, right });

describe("placeMenu", () => {
  it("opens below and right-aligned when it fits", () => {
    expect(placeMenu(button(100), menu, vp)).toEqual({ top: 134, left: 680, side: "below" });
  });

  it("opens above for the last row near the bottom of the viewport", () => {
    // the bug: last group row, menu was cut off below the table
    const p = placeMenu(button(700), menu, vp);
    expect(p.side).toBe("above");
    expect(p.top).toBe(700 - 4 - 400);
    expect(p.maxHeight).toBeUndefined();
  });

  it("limits the height on the roomier side when it fits nowhere", () => {
    const p = placeMenu(button(300), { width: 320, height: 700 }, vp);
    expect(p.side).toBe("below");
    expect(p.maxHeight).toBe(800 - 330 - 4 - 8);
    expect(p.top).toBe(334);
  });

  it("stays inside the viewport horizontally", () => {
    expect(placeMenu(button(100, 150), menu, vp).left).toBe(8); // would start left of the screen
    expect(placeMenu(button(100, 1300), menu, vp).left).toBe(1200 - 8 - 320); // button partly off-screen
  });
});
