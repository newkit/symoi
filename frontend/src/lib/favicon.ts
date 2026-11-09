import type { StatusColor } from "../api/types";

/** Overall health of all servers; null = nothing to report (no data or only unknown servers). */
export type OverallHealth = "green" | "yellow" | "red" | null;

export function overallHealth(statuses: StatusColor[]): OverallHealth {
  if (statuses.includes("red")) return "red";
  if (statuses.includes("yellow")) return "yellow";
  if (statuses.includes("green")) return "green";
  return null;
}

// same colors as the UI (index.css status colors, logo = Tailwind blue-600)
const BACKGROUND: Record<"green" | "yellow" | "red" | "logo", string> = {
  logo: "#2563eb",
  green: "#0ca30c",
  yellow: "#fab219",
  red: "#d03b3b",
};

/** lucide "activity" icon (the ECG curve of the SymoAI logo), 24×24 units */
const ECG_PATH =
  "M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2";

/** Logo colors for a health state: square background and curve (dark on yellow for contrast). */
export function healthColors(health: OverallHealth): { background: string; foreground: string } {
  return { background: BACKGROUND[health ?? "logo"], foreground: health === "yellow" ? "#3f2a00" : "#ffffff" };
}

export function healthLabel(health: OverallHealth): string {
  switch (health) {
    case "green":
      return "All servers healthy";
    case "yellow":
      return "Some servers need attention";
    case "red":
      return "Some servers have critical issues";
    default:
      return "SymoAI";
  }
}

/** The SymoAI logo – rounded square with the ECG curve – in the color of the overall health. */
export function faviconSvg(health: OverallHealth): string {
  const { background: bg, foreground: fg } = healthColors(health);
  // geometry of the sidebar logo: 28px square, 8px radius, 16px icon centered
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28">` +
    `<rect width="28" height="28" rx="8" fill="${bg}"/>` +
    `<path transform="translate(6 6) scale(0.6667)" d="${ECG_PATH}" fill="none" stroke="${fg}" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>` +
    `</svg>`
  );
}

export function faviconHref(health: OverallHealth): string {
  return `data:image/svg+xml,${encodeURIComponent(faviconSvg(health))}`;
}

/** Replace the page's favicon (creates the <link rel="icon"> if missing). */
export function setFavicon(health: OverallHealth): void {
  let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
  if (!link) {
    link = document.createElement("link");
    link.rel = "icon";
    document.head.appendChild(link);
  }
  link.type = "image/svg+xml";
  link.href = faviconHref(health);
}
