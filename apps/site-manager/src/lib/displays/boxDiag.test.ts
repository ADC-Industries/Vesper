import { describe, expect, it } from "vitest";
import type { DiagReport, DiagSection, IdnDoctorReport } from "$protocol";
import { boxDiagError, markTone, sectionState, untilIdn } from "./boxDiag";

const section = (mark: DiagSection["mark"], marks: DiagSection["mark"][]): DiagSection => ({
  id: "displayBox",
  title: "Display box",
  mark,
  checks: marks.map((m, i) => ({ id: `c${i}`, mark: m, text: "found" })),
});

const idn = (headline: string): IdnDoctorReport => ({
  ran: true,
  startedUnixMs: 1,
  durationMs: 4200,
  level: "ok",
  headline,
  problems: 0,
  warnings: 0,
  groups: [],
  facts: null,
});

const report = (over: Partial<DiagReport> = {}): DiagReport => ({
  product: "vesper-mosaic-display",
  version: "0.2.0",
  atUnixMs: 1,
  mark: "ok",
  headline: "Everything checked works.",
  problems: 0,
  warnings: 0,
  sections: [section("ok", ["ok"])],
  ...over,
});

describe("a display box's diagnostics", () => {
  it("gives each mark the Diagnostics dialog's tone", () => {
    expect([markTone("ok"), markTone("skipped"), markTone("warn"), markTone("fail")]).toEqual(["ok", "skip", "warn", "error"]);
  });

  it("says a section's state in words", () => {
    expect(sectionState(section("fail", ["fail", "fail", "warn"]))).toBe("2 problems");
    expect(sectionState(section("warn", ["warn", "ok"]))).toBe("1 thing worth checking");
    expect(sectionState(section("ok", ["ok", "skipped"]))).toBe("All fine");
    expect(sectionState(section("skipped", ["skipped"]))).toBe("Not checked");
  });

  it("says why it couldn't be had", () => {
    const e = (status: number, message = "x") => Object.assign(new Error(message), { status });
    expect(boxDiagError(e(409))).toContain("Vesper Mosaic Display");
    expect(boxDiagError(e(403))).toContain("operators and admins");
    expect(boxDiagError(e(503, "connection refused"))).toBe("The machine didn't answer: connection refused");
  });

  it("waits for IDN's checks on the box, showing each report on the way", async () => {
    const answers = [report({ idnPending: true }), report({ idn: idn("old"), idnPending: true }), report({ idn: idn("new") })];
    const seen: DiagReport[] = [];
    let i = 0;
    const r = await untilIdn(async () => answers[i++]!, (x) => seen.push(x), 5, () => 0);
    expect(r.headline).toBe("new");
    expect(seen).toHaveLength(3);
  });

  it("gives the last report it saw when the checks never finish", async () => {
    const r = await untilIdn(async () => report({ idn: idn("old"), idnPending: true }), () => {}, 3, () => 0);
    expect(r.headline).toBe("old");
    await expect(untilIdn(async () => report({ idnPending: true }), () => {}, 2, () => 0)).rejects.toThrow("didn't finish");
  });
});
