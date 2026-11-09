import { describe, expect, it } from "vitest";
import type { NetLine } from "../api/types";
import { appendLines, classify, MAX_LINES, shortName, stripTimestamp, timeOf, toDisplayLine } from "./netstream";

function line(over: Partial<NetLine> = {}): NetLine {
  return { server_id: 1, server_name: "web01", tool: "tcpdump", err: false, text: "", ts: "2026-11-09T16:00:00.000Z", seq: 1, ...over };
}

describe("classify", () => {
  it("colors tcpdump and tshark lines by protocol", () => {
    expect(classify("IP 10.0.0.1.443 > 10.0.0.2.51000: Flags [S], seq 1", false)).toBe("tcp");
    expect(classify("IP 10.0.0.1.5353 > 224.0.0.251.5353: UDP, length 40", false)).toBe("udp");
    expect(classify("IP 10.0.0.1 > 10.0.0.2: ICMP echo request, id 1", false)).toBe("icmp");
    expect(classify("arp who-has 10.0.0.1 tell 10.0.0.2", false)).toBe("arp");
    expect(classify("10.0.0.1.12345 > 10.0.0.2.53: 12345+ A? example.com. (30)", false)).toBe("dns");
    expect(classify("2026-11-09 10:0.0.1 → 10.0.0.2 TLSv1.3 517 Client Hello (SNI example.com)", false)).toBe("tls");
    expect(classify("10.0.0.2.22 > 10.0.0.1.50000: Flags [P.], seq 1 SSH Transport", false)).toBe("ssh");
    expect(classify("10.0.0.1.80 → 10.0.0.2.51000 HTTP 400 GET /index.html", false)).toBe("http");
    expect(classify("10.0.0.1.80 → 10.0.0.2.51000 TCP 60 51000 → 80 [ACK] Seq=1", false)).toBe("tcp");
    expect(classify("GET /api HTTP/1.1", false)).toBe("http");
  });

  it("separates stderr banners from errors", () => {
    expect(classify("tcpdump: listening on eth0, link-type EN10MB (Ethernet), snapshot length 262144 bytes", true)).toBe("info");
    expect(classify("listening on any", true)).toBe("info");
    expect(classify("0 packets captured", true)).toBe("info");
    expect(classify("tcpdump: eth0: No such device exists", true)).toBe("error");
    expect(classify("sudo: a password is required", true)).toBe("error");
  });
});

describe("stripTimestamp / timeOf", () => {
  it("removes the leading remote timestamp", () => {
    expect(stripTimestamp("2026-11-09 16:37:01.123456 IP 10.0.0.1 > 10.0.0.2: ICMP")).toBe("IP 10.0.0.1 > 10.0.0.2: ICMP");
    expect(stripTimestamp("2026-11-09T16:37:01.123456 10.0.0.1 → 10.0.0.2 TCP 60")).toBe("10.0.0.1 → 10.0.0.2 TCP 60");
    expect(stripTimestamp("2026-11-09 16:37:01 IP 10.0.0.1")).toBe("IP 10.0.0.1");
    expect(stripTimestamp("no timestamp here")).toBe("no timestamp here");
    // a date-like string that is not a leading timestamp stays
    expect(stripTimestamp("GET /2026-11-09 16:37:01")).toBe("GET /2026-11-09 16:37:01");
  });

  it("formats the receive time", () => {
    expect(timeOf("2026-11-09T16:37:01.123Z")).toBe("16:37:01.123");
    expect(timeOf("2026-11-09T16:37:01Z")).toBe("16:37:01");
  });
});

describe("appendLines", () => {
  it("sorts by receive time across servers", () => {
    const a = toDisplayLine(line({ server_id: 1, server_name: "a", ts: "2026-11-09T16:00:02.000Z", seq: 3, text: "a2" }));
    const out = appendLines([a], [line({ server_id: 2, server_name: "b", ts: "2026-11-09T16:00:01.000Z", seq: 4, text: "b1" })]);
    expect(out.map((l) => l.text)).toEqual(["b1", "a2"]);
  });

  it("caps the buffer", () => {
    const many = Array.from({ length: MAX_LINES + 100 }, (_, i) =>
      line({ seq: i, ts: new Date(Date.parse("2026-11-09T16:00:00.000Z") + i).toISOString(), text: `l${i}` }),
    );
    const out = appendLines([], many);
    expect(out.length).toBe(MAX_LINES);
    expect(out[0].text).toBe(`l100`);
    expect(out[out.length - 1].text).toBe(`l${MAX_LINES + 99}`);
  });
});

describe("shortName", () => {
  it("uses the first host label", () => {
    expect(shortName("web01.example.com")).toBe("web01");
    expect(shortName("db1")).toBe("db1");
  });
});
