import { useEffect, useState } from "react";
import { NavLink, Outlet } from "react-router-dom";
import { Activity, ListChecks, Menu, Server, Settings, X } from "lucide-react";
import { api } from "../api/client";
import { useAsync } from "../lib/useAsync";
import { overallHealth, setFavicon } from "../lib/favicon";

const NAV = [
  { to: "/", label: "Status", icon: Activity, end: true },
  { to: "/servers", label: "Servers", icon: Server, end: false },
  { to: "/tasks", label: "Tasks", icon: ListChecks, end: false },
  { to: "/settings", label: "Settings", icon: Settings, end: false },
];

function NavItems({ onNavigate }: { onNavigate?: () => void }) {
  return (
    <nav className="flex flex-col gap-1">
      {NAV.map(({ to, label, icon: Icon, end }) => (
        <NavLink
          key={to}
          to={to}
          end={end}
          onClick={onNavigate}
          className={({ isActive }) =>
            `flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors ${
              isActive
                ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900"
                : "text-zinc-600 hover:bg-zinc-200/60 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100"
            }`
          }
        >
          <Icon className="size-4" />
          {label}
        </NavLink>
      ))}
    </nav>
  );
}

function Brand() {
  return (
    <div className="flex items-center gap-2 px-3 py-1">
      <span className="inline-flex size-7 items-center justify-center rounded-lg bg-blue-600 text-white">
        <Activity className="size-4" />
      </span>
      <span className="text-lg font-semibold tracking-tight">SymoAI</span>
    </div>
  );
}

/** UI version (build time) and backend version (from /api/version). */
function VersionInfo() {
  const backend = useAsync(() => api.version(), []);
  const api_v = backend.data?.version;
  const text = api_v === undefined ? `UI v${__APP_VERSION__}` : api_v === __APP_VERSION__ ? `v${__APP_VERSION__}` : `UI v${__APP_VERSION__} · API v${api_v}`;
  return (
    <span title={`Frontend ${__APP_VERSION__}${api_v ? `, backend ${api_v}` : ""}`} className="font-mono">
      {text}
    </span>
  );
}

/** Favicon in the color of the overall health of all servers (polls the status). */
function useHealthFavicon() {
  const status = useAsync(() => api.status(), [], { refreshMs: 30_000 });
  const health = status.error ? null : status.data ? overallHealth(status.data.map((s) => s.status)) : undefined;
  useEffect(() => {
    // undefined = still loading: keep the static logo
    if (health !== undefined) setFavicon(health);
  }, [health]);
}

export function Layout() {
  useHealthFavicon();
  const [open, setOpen] = useState(false);
  return (
    <div className="min-h-screen md:flex">
      {/* desktop sidebar */}
      <aside className="sticky top-0 hidden h-screen w-56 shrink-0 flex-col gap-6 border-r border-zinc-200 bg-zinc-100/60 p-4 md:flex dark:border-zinc-800 dark:bg-zinc-900/60">
        <Brand />
        <NavItems />
        <div className="mt-auto space-y-0.5 px-3 text-xs text-zinc-400">
          <div>Linux server monitoring</div>
          <VersionInfo />
        </div>
      </aside>
      {/* mobile top bar */}
      <header className="sticky top-0 z-40 flex items-center justify-between border-b border-zinc-200 bg-white/90 px-3 py-2 backdrop-blur md:hidden dark:border-zinc-800 dark:bg-zinc-900/90">
        <Brand />
        <button className="btn-ghost p-2" onClick={() => setOpen((o) => !o)} aria-label="Toggle navigation">
          {open ? <X className="size-5" /> : <Menu className="size-5" />}
        </button>
      </header>
      {open && (
        <div className="border-b border-zinc-200 bg-white p-3 md:hidden dark:border-zinc-800 dark:bg-zinc-900">
          <NavItems onNavigate={() => setOpen(false)} />
          <div className="mt-3 px-3 text-xs text-zinc-400">
            <VersionInfo />
          </div>
        </div>
      )}
      <main className="min-w-0 flex-1 px-4 py-6 sm:px-6 lg:px-8">
        <div className="mx-auto max-w-7xl">
          <Outlet />
        </div>
      </main>
    </div>
  );
}
