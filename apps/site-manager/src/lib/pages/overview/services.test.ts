import { describe, expect, it } from "vitest";
import type { ProgramRole, ProgramStatus } from "$protocol";
import { services, type ServiceFacts } from "./services";

const p = (role: ProgramRole, over: Partial<ProgramStatus> = {}): ProgramStatus => ({ role, state: "running", since: "2026-12-29T12:00:00Z", restarts: 0, ...over });
const all = [p("node"), p("desk"), p("display"), p("switcher"), p("control")];
const facts = (over: Partial<ServiceFacts> = {}): ServiceFacts => ({ programs: all, cantor: { enabled: true, running: true }, transept: { enabled: false, running: false }, codex: true, ...over });
const of = (f: ServiceFacts, name: string) => services(f).find((s) => s.name === name)!;

describe("Overview's Services", () => {
  it("are green when they run and grey when switched off", () => {
    expect(services(facts()).map((s) => [s.name, s.status])).toEqual([
      ["Vesper server", "ok"],
      ["Screens and sound", "ok"],
      ["Codex", "ok"],
      ["Cantor | Live", "ok"],
      ["Transept", "off"],
      ["Site network", "ok"],
    ]);
    expect(of(facts({ codex: false, cantor: null }), "Codex").status).toBe("off");
    expect(of(facts({ cantor: null }), "Cantor | Live").text).toBe("Off");
  });
  it("are red when they crashed, and say how", () => {
    const down = p("desk", { state: "down", restarts: 1, ended: { at: "2026-12-29T12:00:00Z", why: "ended with exit code 1" } });
    expect(of(facts({ programs: [down] }), "Cantor | Live")).toEqual({ name: "Cantor | Live", status: "error", text: "Crashed, starting again", note: "It ended with exit code 1" });
    expect(of(facts({ cantor: { enabled: true, running: false, problem: "no sound card" } }), "Cantor | Live")).toMatchObject({ status: "error", note: "no sound card" });
  });
  it("tell a start and earlier crashes", () => {
    expect(of(facts({ programs: [p("display", { state: "starting" })] }), "Screens and sound").status).toBe("warn");
    expect(of(facts({ programs: [p("display", { restarts: 2 })] }), "Screens and sound").note).toBe("Stopped by itself 2 times since the server started");
    // One process does everything: nothing is listed.
    expect(services(facts({ programs: [] })).filter((s) => s.status === "ok")).toHaveLength(5);
  });
});
