import { useEffect, useRef, useState } from "react";
import { Bell, BellOff, ChevronDown, X } from "lucide-react";
import type { Mute } from "../api/types";
import { muteCategoryLabel, muteDurationLabel, mutedUntilLabel } from "../lib/mute";

/** Button with a dropdown of the configured mute durations. */
export function MuteMenu({
  durations,
  onMute,
  label = "Mute",
  compact = false,
  disabled = false,
}: {
  durations: number[];
  onMute: (seconds: number) => void;
  label?: string;
  compact?: boolean;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      if (e instanceof KeyboardEvent ? e.key === "Escape" : !ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open]);

  return (
    <div ref={ref} className="relative inline-block">
      <button
        type="button"
        className={compact ? "inline-flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800 dark:hover:bg-zinc-800 dark:hover:text-zinc-200" : "btn-secondary"}
        onClick={() => setOpen((o) => !o)}
        disabled={disabled}
        aria-haspopup="menu"
        aria-expanded={open}
        title={label}
      >
        <BellOff className={compact ? "size-3.5" : "size-4"} />
        {label}
        <ChevronDown className={compact ? "size-3" : "size-3.5"} />
      </button>
      {open && (
        <ul role="menu" className="absolute right-0 z-30 mt-1 min-w-36 overflow-hidden rounded-md border border-zinc-200 bg-white py-1 text-sm shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {durations.map((d) => (
            <li key={d}>
              <button
                type="button"
                role="menuitem"
                className="block w-full px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800"
                onClick={() => {
                  setOpen(false);
                  onMute(d);
                }}
              >
                {muteDurationLabel(d)}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Chips for active mutes with an unmute button each. */
export function ActiveMutes({ mutes, onUnmute, busy }: { mutes: Mute[]; onUnmute?: (m: Mute) => void; busy?: boolean }) {
  if (mutes.length === 0) return null;
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-xs">
      <span className="inline-flex items-center gap-1 text-zinc-500">
        <BellOff className="size-3.5" /> Muted:
      </span>
      {mutes.map((m) => (
        <span
          key={m.id}
          className="inline-flex items-center gap-1 rounded-full bg-zinc-100 py-0.5 pl-2 pr-1 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300"
          title={m.reason || undefined}
        >
          <strong className="font-medium">{muteCategoryLabel(m.category)}</strong> {mutedUntilLabel(m)}
          {onUnmute && (
            <button
              type="button"
              className="rounded-full p-0.5 hover:bg-zinc-200 disabled:opacity-50 dark:hover:bg-zinc-700"
              onClick={() => onUnmute(m)}
              disabled={busy}
              aria-label={`Unmute ${muteCategoryLabel(m.category)}`}
              title="Unmute"
            >
              <X className="size-3" />
            </button>
          )}
        </span>
      ))}
    </div>
  );
}

/** Small unmute button for a muted issue row. */
export function UnmuteButton({ onClick, disabled }: { onClick: () => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      className="inline-flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
      onClick={onClick}
      disabled={disabled}
    >
      <Bell className="size-3.5" /> Unmute
    </button>
  );
}
