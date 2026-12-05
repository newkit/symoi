import type { Me, Role } from "../api/types";

/** Roles from least to most rights (same order as the backend). */
export const ROLES: Role[] = ["viewer", "operator", "admin"];

export const ROLE_LABELS: Record<Role, string> = {
  viewer: "Viewer",
  operator: "Operator",
  admin: "Admin",
};

export const ROLE_DESCRIPTIONS: Record<Role, string> = {
  viewer: "sees status, results, logs and runs",
  operator: "also runs tasks (incl. maintenance), mutes alarms, network analysis and console",
  admin: "also changes servers, tasks, playbooks, settings, SSH keys and users",
};

/** Whether the user has at least the given role. */
export function hasRole(me: Pick<Me, "role"> | null | undefined, min: Role): boolean {
  if (!me) return false;
  return ROLES.indexOf(me.role) >= ROLES.indexOf(min);
}

/** Client side check of the backend's password rules (the backend checks again). */
export function passwordProblem(username: string, pw: string, confirm: string): string | null {
  if ([...pw].length < 12) return "at least 12 characters";
  if (pw.trim().toLowerCase() === username.trim().toLowerCase()) return "must not be the user name";
  if (pw !== confirm) return "the passwords do not match";
  return null;
}

const ACTION_LABELS: Record<string, string> = {
  login: "logged in",
  login_failed: "failed login",
  logout: "logged out",
  password_changed: "changed the password",
  password_reset: "reset the password of",
  user_created: "created user",
  user_changed: "changed user",
  user_deleted: "deleted user",
  user_set: "set user (command line)",
  notification_channel_created: "created notification channel",
  notification_channel_updated: "changed notification channel",
  notification_channel_deleted: "deleted notification channel",
};

/** Readable text of an audit log action. */
export function auditActionLabel(action: string): string {
  return ACTION_LABELS[action] ?? action.replaceAll("_", " ");
}
