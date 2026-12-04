import { createContext, useCallback, useContext, useEffect, useState, type FormEvent, type ReactNode } from "react";
import { Activity, KeyRound, LogIn } from "lucide-react";
import { api, ApiError, errorMessage, UNAUTHORIZED_EVENT } from "../api/client";
import type { Me, Role } from "../api/types";
import { hasRole, passwordProblem } from "../lib/auth";
import { Spinner } from "./ui";

interface AuthApi {
  me: Me;
  /** at least this role */
  can: (min: Role) => boolean;
  logout: () => Promise<void>;
  /** after a password change */
  setMe: (me: Me) => void;
}

const AuthContext = createContext<AuthApi | null>(null);

/** The logged-in user (only inside <AuthProvider>, which renders the app only after a login). */
export function useAuth(): AuthApi {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth outside of AuthProvider");
  return ctx;
}

/** Shorthand: does the logged-in user have at least this role? */
export function useCan(min: Role): boolean {
  return useAuth().can(min);
}

type State = { kind: "loading" } | { kind: "anonymous"; message?: string } | { kind: "error"; message: string } | { kind: "user"; me: Me };

/**
 * Shows the login page until there is a session, then the forced password
 * change if needed, then the app. A 401 of any request (session ended)
 * returns to the login page.
 */
export function AuthProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<State>({ kind: "loading" });

  const load = useCallback(async () => {
    try {
      setState({ kind: "user", me: await api.me() });
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setState({ kind: "anonymous" });
      else setState({ kind: "error", message: errorMessage(e) });
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    const onUnauthorized = () =>
      setState((s) => (s.kind === "user" ? { kind: "anonymous", message: "Your session has ended – please log in again." } : s));
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
  }, []);

  const logout = useCallback(async () => {
    try {
      await api.logout();
    } catch {
      // the session may already be gone
    }
    setState({ kind: "anonymous" });
  }, []);

  if (state.kind === "loading") {
    return (
      <div className="flex min-h-screen items-center justify-center">
        <Spinner />
      </div>
    );
  }
  if (state.kind === "error") {
    return (
      <AuthFrame title="Symoi is not reachable">
        <p className="text-sm text-red-600 dark:text-red-400">{state.message}</p>
        <button className="btn-primary mt-4 w-full justify-center" onClick={() => void load()}>
          Retry
        </button>
      </AuthFrame>
    );
  }
  if (state.kind === "anonymous") {
    return <LoginPage message={state.message} onLogin={(me) => setState({ kind: "user", me })} />;
  }
  const me = state.me;
  if (me.must_change_password) {
    return (
      <AuthFrame title="Choose a new password" subtitle={`Logged in as ${me.username}. The current password is a one-time password.`}>
        <ChangePasswordForm username={me.username} onDone={(m) => setState({ kind: "user", me: m })} />
        <button className="btn-ghost mt-3 w-full justify-center text-sm" onClick={() => void logout()}>
          Log out
        </button>
      </AuthFrame>
    );
  }
  const value: AuthApi = {
    me,
    can: (min) => hasRole(me, min),
    logout,
    setMe: (m) => setState({ kind: "user", me: m }),
  };
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

function AuthFrame({ title, subtitle, children }: { title: string; subtitle?: string; children: ReactNode }) {
  return (
    <div className="flex min-h-screen items-center justify-center bg-zinc-100/60 p-4 dark:bg-zinc-950">
      <div className="card w-full max-w-sm p-6">
        <div className="mb-5 flex items-center gap-2">
          <span className="inline-flex size-8 items-center justify-center rounded-lg bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900">
            <Activity className="size-4" strokeWidth={2.5} />
          </span>
          <span className="text-lg font-semibold tracking-tight">Symoi</span>
        </div>
        <h1 className="text-base font-semibold">{title}</h1>
        {subtitle && <p className="mt-1 text-sm text-zinc-500 dark:text-zinc-400">{subtitle}</p>}
        <div className="mt-4">{children}</div>
      </div>
    </div>
  );
}

function LoginPage({ message, onLogin }: { message?: string; onLogin: (me: Me) => void }) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onLogin(await api.login(username.trim(), password));
    } catch (err) {
      setError(errorMessage(err));
      setPassword("");
    } finally {
      setBusy(false);
    }
  };

  return (
    <AuthFrame title="Log in" subtitle={message}>
      <form onSubmit={submit} className="space-y-3">
        <div>
          <label className="label" htmlFor="login-user">
            User name
          </label>
          <input id="login-user" className="input" autoComplete="username" autoFocus value={username} onChange={(e) => setUsername(e.target.value)} required />
        </div>
        <div>
          <label className="label" htmlFor="login-password">
            Password
          </label>
          <input
            id="login-password"
            className="input"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
          />
        </div>
        {error && (
          <p role="alert" className="text-sm text-red-600 dark:text-red-400">
            {error}
          </p>
        )}
        <button type="submit" className="btn-primary w-full justify-center" disabled={busy || !username || !password}>
          <LogIn className="size-4" /> {busy ? "Logging in…" : "Log in"}
        </button>
        <p className="help">
          First start: the user <code className="font-mono">admin</code> and its initial password are printed in the Symoi log (
          <code className="font-mono">journalctl --user -u symoi</code> or <code className="font-mono">scripts/run.sh logs</code>).
        </p>
      </form>
    </AuthFrame>
  );
}

/** Change the own password (current password + new password twice). */
export function ChangePasswordForm({ username, onDone }: { username: string; onDone: (me: Me) => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const problem = next || confirm ? passwordProblem(username, next, confirm) : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onDone(await api.changePassword(current, next));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={submit} className="space-y-3">
      <div>
        <label className="label" htmlFor="pw-current">
          Current password
        </label>
        <input id="pw-current" className="input" type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} required />
      </div>
      <div>
        <label className="label" htmlFor="pw-new">
          New password
        </label>
        <input id="pw-new" className="input" type="password" autoComplete="new-password" value={next} onChange={(e) => setNext(e.target.value)} required />
        <p className="help">At least 12 characters, not the user name.</p>
      </div>
      <div>
        <label className="label" htmlFor="pw-confirm">
          Repeat the new password
        </label>
        <input id="pw-confirm" className="input" type="password" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required />
      </div>
      {(problem || error) && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {error ?? problem}
        </p>
      )}
      <button type="submit" className="btn-primary w-full justify-center" disabled={busy || !current || problem !== null || !next}>
        <KeyRound className="size-4" /> {busy ? "Saving…" : "Change password"}
      </button>
    </form>
  );
}
