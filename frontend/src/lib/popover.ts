export interface Rect {
  top: number;
  bottom: number;
  left: number;
  right: number;
}

export interface Placement {
  top: number;
  left: number;
  /** set when the menu does not fit on either side: scroll inside it */
  maxHeight?: number;
  side: "below" | "above";
}

/**
 * Position (viewport coordinates, for `position: fixed`) of a dropdown menu
 * anchored to a button: right-aligned with the button, below it if it fits
 * (or if there is more room below than above), otherwise above; kept inside
 * the viewport with `margin`. Rendered in a portal, the menu is not clipped
 * by scrolling containers such as an `overflow-x-auto` table wrapper.
 */
export function placeMenu(
  anchor: Rect,
  menu: { width: number; height: number },
  viewport: { width: number; height: number },
  gap = 4,
  margin = 8,
): Placement {
  const below = viewport.height - anchor.bottom - gap - margin;
  const above = anchor.top - gap - margin;
  const side = menu.height <= below || below >= above ? "below" : "above";
  const room = Math.max(0, side === "below" ? below : above);
  const height = Math.min(menu.height, room);
  const top = side === "below" ? anchor.bottom + gap : anchor.top - gap - height;
  const left = Math.min(Math.max(margin, anchor.right - menu.width), Math.max(margin, viewport.width - margin - menu.width));
  return { top, left, side, ...(menu.height > room ? { maxHeight: room } : {}) };
}
