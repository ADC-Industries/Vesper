import { describe, expect, it } from "vitest";
import type { ReadyCheck, ReadySeverity } from "$protocol";
import { PLACES, readyGroups, readyHeadline } from "./readyCheck";

const check = (...severities: ReadySeverity[]): ReadyCheck => ({
  playlist: "p",
  name: "Sunday",
  checkedAt: "2026-12-26T18:00:00Z",
  findings: severities.map((severity, i) => ({ area: "items", severity, text: `Finding ${i}` })),
});

describe("Check Ready", () => {
  it("groups the findings, problems first, without empty groups", () => {
    const g = readyGroups(check("ok", "problem", "ok", "problem"));
    expect(g.map((x) => [x.title, x.findings.map((f) => f.text)])).toEqual([
      ["Problems", ["Finding 1", "Finding 3"]],
      ["Fine", ["Finding 0", "Finding 2"]],
    ]);
  });

  it("has a button only for what Oriel itself can open", () => {
    const here = Object.entries(PLACES).filter(([, p]) => p.here);
    expect(here.map(([id]) => id)).toEqual(["screens", "videoInputs", "displays"]);
    for (const p of Object.values(PLACES)) if (!p.here) expect(p.label).toMatch(/^Vesper Site Manager ▸ /);
  });

  it("says in one line how it stands", () => {
    expect(readyHeadline(check("ok", "ok"))).toEqual({ tone: "ok", title: "Ready", detail: "Everything checked is fine." });
    expect(readyHeadline(check("warning", "ok"))).toEqual({ tone: "warning", title: "Almost ready", detail: "No problems, but 1 thing is worth a look." });
    expect(readyHeadline(check("problem"))).toEqual({ tone: "problem", title: "1 problem to fix", detail: "Everything else is fine." });
    expect(readyHeadline(check("problem", "problem", "warning", "warning"))).toEqual({
      tone: "problem",
      title: "2 problems to fix",
      detail: "2 things are worth a look too.",
    });
  });
});
