import { describe, expect, it } from "vitest";
import type { NotificationChannel } from "../api/types";
import {
  buildConfig, channelTarget, emptyForm, formFromChannel, formFromConfig, inputFromForm, missingFields, quietHoursLabel, quietHoursProblem,
} from "./notifications";

const channel = (extra: Partial<NotificationChannel> = {}): NotificationChannel => ({
  id: 1, name: "Ops mail", kind: "email", enabled: true,
  config: { host: "smtp.example.org", security: "tls", port: 465, username: "symoi", from: "symoi@example.org", to: ["a@example.org", "b@example.org"] },
  secrets_set: ["password"], min_severity: "critical", notify_recovery: false, repeat_minutes: 120,
  quiet_start: "22:00", quiet_end: "07:00", created_at: "2026-12-05T10:00:00Z", ...extra,
});

describe("channel config form", () => {
  it("fills the form from a channel; secrets stay empty", () => {
    const f = formFromConfig("email", channel().config);
    expect(f).toEqual({ host: "smtp.example.org", security: "tls", port: "465", username: "symoi", password: "", from: "symoi@example.org", to: "a@example.org, b@example.org" });
    expect(formFromConfig("email").security).toBe("starttls");
    expect(formFromConfig("ntfy")).toEqual({ server: "", topic: "", token: "" });
  });

  it("builds the API config: numbers, lists, empty fields left out", () => {
    const cfg = buildConfig("email", { host: " smtp.x ", security: "starttls", port: "", username: "", password: "", from: "a@b.c", to: "x@y.z;\n u@v.w ,," });
    expect(cfg).toEqual({ host: "smtp.x", security: "starttls", from: "a@b.c", to: ["x@y.z", "u@v.w"] });
    expect(buildConfig("email", { host: "h", port: "2525", from: "a", to: "b" }).port).toBe(2525);
  });

  it("keeps, replaces or clears secrets", () => {
    expect(buildConfig("gotify", { url: "https://g", token: "" })).toEqual({ url: "https://g" }); // keep the stored token
    expect(buildConfig("gotify", { url: "https://g", token: " T0k " }).token).toBe(" T0k "); // secrets are not trimmed
    expect(buildConfig("webhook", { url: "https://h", authorization: "Bearer x" }, new Set(["authorization"])).authorization).toBe("");
  });

  it("lists missing required fields", () => {
    expect(missingFields("email", formFromConfig("email"))).toEqual(["SMTP server", "From", "To"]);
    expect(missingFields("email", { host: "h", from: "a@b.c", to: " , " })).toEqual(["To"]);
    expect(missingFields("gotify", { url: "https://g", token: "" })).toEqual(["Application token"]);
    expect(missingFields("gotify", { url: "https://g", token: "" }, ["token"])).toEqual([]); // stored token
    expect(missingFields("webhook", { url: "https://h", authorization: "" })).toEqual([]);
  });
});

describe("channel display", () => {
  it("describes the target", () => {
    expect(channelTarget(channel())).toBe("a@example.org, b@example.org");
    expect(channelTarget({ kind: "ntfy", config: { server: "https://ntfy.sh", topic: "symoi" } })).toBe("ntfy.sh/symoi");
    expect(channelTarget({ kind: "ntfy", config: { topic: "t" } })).toBe("ntfy.sh/t");
    expect(channelTarget({ kind: "gotify", config: { url: "https://gotify.lan:8443/x" } })).toBe("gotify.lan:8443");
    expect(channelTarget({ kind: "webhook", config: { url: "not a url" } })).toBe("not a url");
  });

  it("checks and labels quiet hours", () => {
    expect(quietHoursProblem("", "")).toBeNull();
    expect(quietHoursProblem("22:00", "7:00")).toBeNull();
    expect(quietHoursProblem("22:00", "")).toMatch(/start and an end/);
    expect(quietHoursProblem("24:00", "07:00")).toMatch(/HH:MM/);
    expect(quietHoursProblem("22", "07")).toMatch(/HH:MM/);
    expect(quietHoursLabel(channel())).toBe("22:00–07:00");
    expect(quietHoursLabel(channel({ quiet_start: null, quiet_end: null }))).toBeNull();
  });
});

describe("channel form ↔ API input", () => {
  it("round-trips a channel without sending its secret", () => {
    const input = inputFromForm(formFromChannel(channel()));
    expect(input).toEqual({
      name: "Ops mail", kind: "email", enabled: true,
      config: { host: "smtp.example.org", security: "tls", port: 465, username: "symoi", from: "symoi@example.org", to: ["a@example.org", "b@example.org"] },
      min_severity: "critical", notify_recovery: false, repeat_minutes: 120, quiet_start: "22:00", quiet_end: "07:00",
    });
    expect("password" in input.config).toBe(false);
  });

  it("maps empty repeat and quiet hours to null", () => {
    const f = { ...emptyForm("ntfy"), name: " Phone ", config: { server: "", topic: "alerts", token: "" } };
    expect(inputFromForm(f)).toEqual({
      name: "Phone", kind: "ntfy", enabled: true, config: { topic: "alerts" },
      min_severity: "warning", notify_recovery: true, repeat_minutes: null, quiet_start: null, quiet_end: null,
    });
  });
});
