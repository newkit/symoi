import { describe, expect, it } from "vitest";
import { auditActionLabel, hasRole, passwordProblem, ROLES } from "./auth";

describe("hasRole", () => {
  it("orders the roles like the backend", () => {
    expect(ROLES).toEqual(["viewer", "operator", "admin"]);
    expect(hasRole({ role: "admin" }, "operator")).toBe(true);
    expect(hasRole({ role: "operator" }, "operator")).toBe(true);
    expect(hasRole({ role: "operator" }, "admin")).toBe(false);
    expect(hasRole({ role: "viewer" }, "operator")).toBe(false);
    expect(hasRole({ role: "viewer" }, "viewer")).toBe(true);
  });
  it("is false without a user", () => {
    expect(hasRole(null, "viewer")).toBe(false);
    expect(hasRole(undefined, "viewer")).toBe(false);
  });
});

describe("passwordProblem", () => {
  it("checks length, user name and confirmation", () => {
    expect(passwordProblem("bob", "short", "short")).toMatch(/12/);
    expect(passwordProblem("bob.builder1", "BOB.builder1", "BOB.builder1")).toMatch(/user name/);
    expect(passwordProblem("bob", "long enough pw", "long enough px")).toMatch(/match/);
    expect(passwordProblem("bob", "long enough pw", "long enough pw")).toBeNull();
  });
  it("counts characters, not bytes", () => {
    expect(passwordProblem("bob", "äöüäöüäöüäö", "äöüäöüäöüäö")).toMatch(/12/);
    expect(passwordProblem("bob", "äöüäöüäöüäöü", "äöüäöüäöüäöü")).toBeNull();
  });
});

describe("auditActionLabel", () => {
  it("has labels and a fallback", () => {
    expect(auditActionLabel("login_failed")).toBe("failed login");
    expect(auditActionLabel("console_opened")).toBe("console opened");
  });
});
