import { describe, expect, it } from "vitest";
import type { IdnDoctorGroup, IdnDoctorReport } from "$protocol";
import { errorText, groupState, startsOpen, summary, tone } from "./idnDoctor";

const group = (status: IdnDoctorGroup["status"], statuses: IdnDoctorGroup["status"][]): IdnDoctorGroup => ({
  id: "discovery",
  title: "Sources",
  about: "Which senders this machine can see.",
  status,
  checks: statuses.map((s, i) => ({ id: `c${i}`, title: "Check", status: s, explanation: "found" })),
});

describe("IDN network checks", () => {
  it("gives each status a tone", () => {
    expect([tone("ok"), tone("skipped"), tone("warning"), tone("failed")]).toEqual(["ok", "skip", "warn", "error"]);
  });

  it("opens groups with something to look at and collapses fine ones", () => {
    expect(startsOpen(group("failed", ["failed", "ok"]))).toBe(true);
    expect(startsOpen(group("warning", ["warning"]))).toBe(true);
    expect(startsOpen(group("ok", ["ok", "skipped"]))).toBe(false);
    expect(startsOpen(group("skipped", ["skipped"]))).toBe(false);
  });

  it("says a group's state in words", () => {
    expect(groupState(group("failed", ["failed", "failed", "warning"]))).toBe("2 problems");
    expect(groupState(group("warning", ["warning", "ok"]))).toBe("1 thing worth checking");
    expect(groupState(group("ok", ["ok"]))).toBe("All fine");
    expect(groupState(group("skipped", ["skipped"]))).toBe("Not checked");
  });

  it("summarises a report, or why it didn't run", () => {
    const r: IdnDoctorReport = {
      ran: true,
      startedUnixMs: 0,
      durationMs: 4200,
      level: "problem",
      headline: "One problem",
      problems: 1,
      warnings: 2,
      groups: [],
      facts: {},
    };
    expect(summary(r)).toBe("1 problem, 2 worth checking · checked in 4.2 s");
    expect(summary({ ...r, ran: false, problem: "IDN's checks didn't finish within 45 s" })).toBe(
      "IDN's checks didn't finish within 45 s",
    );
  });

  it("explains a refusal in plain words", () => {
    expect(errorText({ status: 403 })).toMatch(/operators and admins/);
    expect(errorText(new Error("boom"))).toBe("boom");
  });
});
