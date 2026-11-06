import { describe, expect, it } from "vitest";
import type { TaskParamSpec } from "../api/types";
import { buildParamDefaults, formToParams, paramsToForm } from "./params";

const specs: TaskParamSpec[] = [
  { key: "target", label: "Target", type: "string", default: "1.1.1.1", help: "" },
  { key: "count", label: "Count", type: "number", default: 4, help: "" },
  { key: "port", label: "Port", type: "number", default: null, help: "" },
  { key: "journal", label: "Journal", type: "boolean", default: true, help: "" },
  { key: "paths", label: "Paths", type: "string_list", default: ["/var/log/messages", "/var/log/syslog"], help: "" },
];

describe("buildParamDefaults", () => {
  it("builds typed defaults", () => {
    expect(buildParamDefaults(specs)).toEqual({
      target: "1.1.1.1",
      count: 4,
      port: null,
      journal: true,
      paths: ["/var/log/messages", "/var/log/syslog"],
    });
  });
  it("handles empty spec and bad defaults", () => {
    expect(buildParamDefaults([])).toEqual({});
    expect(
      buildParamDefaults([
        { key: "b", label: "", type: "boolean", default: null, help: "" },
        { key: "l", label: "", type: "string_list", default: null, help: "" },
      ]),
    ).toEqual({ b: false, l: [] });
  });
});

describe("paramsToForm / formToParams", () => {
  it("prefills defaults as form values", () => {
    expect(paramsToForm(specs)).toEqual({
      target: "1.1.1.1",
      count: "4",
      port: "",
      journal: true,
      paths: "/var/log/messages\n/var/log/syslog",
    });
  });
  it("existing values override defaults", () => {
    const f = paramsToForm(specs, { target: "example.com", journal: false });
    expect(f.target).toBe("example.com");
    expect(f.journal).toBe(false);
    expect(f.count).toBe("4");
  });
  it("round-trips and parses", () => {
    const { params, errors } = formToParams(specs, {
      target: "8.8.8.8",
      count: " 10 ",
      port: "",
      journal: false,
      paths: " /a \n\n/b\n",
    });
    expect(errors).toEqual({});
    expect(params).toEqual({ target: "8.8.8.8", count: 10, port: null, journal: false, paths: ["/a", "/b"] });
  });
  it("reports invalid numbers", () => {
    const { errors } = formToParams(specs, { ...paramsToForm(specs), count: "abc" });
    expect(errors.count).toBeDefined();
  });
});
