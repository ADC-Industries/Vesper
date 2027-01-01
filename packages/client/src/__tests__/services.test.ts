import { describe, expect, it } from "vitest";
import type { ServerServices, ServiceStatus } from "$protocol";
import { ApiRequestError } from "../rest";
import { canRestart, changeService, liveAnswer, serviceAnswer, serviceLight, serviceNote, serviceQuestions, untilBack, type ServiceAnswer, type ServiceQuestion } from "../services";

const service = (over: Partial<ServiceStatus> = {}): ServiceStatus => ({
  id: "cantor",
  name: "Cantor",
  about: "The sound desk",
  enabled: true,
  state: "running",
  uses: [],
  offMeans: "The room has no sound from this desk.",
  restarts: 0,
  ...over,
});
const answer: ServerServices = { server: "Booth A", reachable: true, at: "2026-12-30T10:00:00Z", services: [] };
const used = service({ uses: [{ kind: "app", text: "Cantor | Live on Sound PC" }, { kind: "recording", text: "Recording “Sunday” for 42 minutes" }] });

/** Answers the questions with `yes` in turn and the changes with `answers` in turn. */
function app(yes: boolean[], answers: ServiceAnswer[]) {
  const asked: ServiceQuestion[] = [];
  const sent: boolean[] = [];
  return {
    asked,
    sent,
    ask: async (q: ServiceQuestion) => (asked.push(q), yes.shift() ?? false),
    send: async (confirm: boolean) => (sent.push(confirm), answers.shift() ?? null),
  };
}
const steps = (a: ReturnType<typeof app>) => a.asked.map((q) => q.step);

describe("a service in words", () => {
  it("has a light and a word for each state", () => {
    expect(serviceLight(service())).toEqual({ status: "ok", text: "Running" });
    expect(serviceLight(service({ state: "off" }))).toEqual({ status: "off", text: "Off" });
    expect(serviceLight(service({ state: "starting" })).text).toBe("Starting");
    expect(serviceLight(service({ state: "stopping" })).text).toBe("Stopping");
    expect(serviceLight(service({ state: "down", restarts: 2, problem: "it crashed" }))).toEqual({ status: "error", text: "Crashed, starting again" });
    expect(serviceLight(service({ state: "down", problem: "No sound card was found" })).text).toBe("Not running");
  });
  it("says why it doesn't run, else how often it stopped", () => {
    expect(serviceNote(service())).toBeNull();
    expect(serviceNote(service({ restarts: 1 }))).toBe("Stopped by itself once since the server started");
    expect(serviceNote(service({ restarts: 3, problem: "No sound card was found" }))).toBe("No sound card was found");
  });
});

describe("the questions before a change", () => {
  it("asks once when nobody uses it, never to turn it on", () => {
    expect(serviceQuestions(service(), "on", "Booth A", [])).toEqual([]);
    const [q, ...rest] = serviceQuestions(service(), "off", "Booth A", []);
    expect(rest).toEqual([]);
    expect(q).toMatchObject({ step: "free", title: "Turn off Cantor on Booth A?", confirm: "Turn off" });
    expect(serviceQuestions(service(), "restart", "Booth A", [])[0]!.confirm).toBe("Restart");
  });
  it("names who uses it, then says what stops", () => {
    const [first, last] = serviceQuestions(service(), "off", "Booth A", ["Oriel on Booth PC"]);
    expect(first).toMatchObject({ step: "inUse", uses: ["Oriel on Booth PC"], confirm: "Turn off anyway" });
    expect(last).toMatchObject({ step: "last", confirm: "Turn off Cantor" });
    expect(last!.text).toContain("The room has no sound from this desk.");
  });
  it("says of a restart that it starts again, never that it stays off", () => {
    const [first, last] = serviceQuestions(service(), "restart", "Booth A", ["x"]);
    expect([first!.confirm, last!.confirm]).toEqual(["Restart anyway", "Restart Cantor"]);
    expect(last!.text).toBe("Cantor stops for a few seconds and starts again. The room has no sound from this desk.");
    expect(serviceQuestions(service(), "restart", "Booth A", [])[0]!.text).toBe("Nobody is using it now. Cantor stops for a few seconds and starts again.");
  });
  it("speaks of the screens as many", () => {
    const screens = service({ id: "screens", name: "Screens", offMeans: "The screens go dark." });
    const [first, last] = serviceQuestions(screens, "restart", "Booth A", ["x"]);
    expect(first!.title).toBe("Screens are in use on Booth A");
    expect(last!.text).toBe("Screens stop for a few seconds and start again. The screens go dark.");
    expect(serviceQuestions(screens, "off", "Booth A", ["x"])[1]!.text).toBe("The screens go dark. They stay off until someone turns them on again.");
  });
  it("offers Restart for all but the Codex, which comes anew with the core", () => {
    expect([canRestart({ id: "cantor" }), canRestart({ id: "core" }), canRestart({ id: "codex" })]).toEqual([true, true, false]);
  });
});

describe("a change", () => {
  it("is sent without a question to turn on, after one when nobody uses it", async () => {
    const on = app([], [{ services: answer }]);
    expect(await changeService(service({ enabled: false, state: "off" }), "on", "Booth A", on)).toBe(answer);
    expect(on.sent).toEqual([false]);
    const off = app([true], [{ services: answer }]);
    expect(await changeService(service(), "off", "Booth A", off)).toBe(answer);
    expect(steps(off)).toEqual(["free"]);
    expect(off.sent).toEqual([false]);
  });
  it("is confirmed only after both steps when in use", async () => {
    const a = app([true, true], [{ services: answer }]);
    await changeService(used, "off", "Booth A", a);
    expect(steps(a)).toEqual(["inUse", "last"]);
    expect(a.asked[0]!.uses).toEqual(["Cantor | Live on Sound PC", "Recording “Sunday” for 42 minutes"]);
    expect(a.sent).toEqual([true]);
  });
  it("isn't sent when either step is cancelled", async () => {
    for (const yes of [[false], [true, false]]) {
      const a = app(yes, []);
      expect(await changeService(used, "restart", "Booth A", a)).toBeNull();
      expect(a.sent).toEqual([]);
    }
  });
  it("asks from the first step again when somebody came in between", async () => {
    const a = app([true, true, true], [{ live: ["Oriel on Booth PC"] }, { services: answer }]);
    expect(await changeService(service(), "off", "Booth A", a)).toBe(answer);
    expect(steps(a)).toEqual(["free", "inUse", "last"]);
    expect(a.asked[1]!.uses).toEqual(["Oriel on Booth PC"]);
    expect(a.sent).toEqual([false, true]);
  });
  it("ends quietly when it didn't happen", async () => {
    expect(await changeService(service(), "off", "Booth A", app([true], [null]))).toBeNull();
  });
});

describe("a 409 liveShow", () => {
  it("names who uses the service, at least with the server's words", () => {
    expect(liveAnswer(new ApiRequestError("liveShow", "in use", 409, null, undefined, null, ["Oriel on Booth PC"]))).toEqual({ live: ["Oriel on Booth PC"] });
    expect(liveAnswer({ code: "liveShow", message: "It is in use" })).toEqual({ live: ["It is in use"] });
    expect(liveAnswer(new ApiRequestError("conflict", "always on", 409))).toBeNull();
  });
  it("is an answer; another refusal is thrown", async () => {
    expect(await serviceAnswer(Promise.resolve(answer))).toEqual({ services: answer });
    expect(await serviceAnswer(Promise.reject(new ApiRequestError("liveShow", "in use", 409)))).toEqual({ live: ["in use"] });
    await expect(serviceAnswer(Promise.reject(new ApiRequestError("conflict", "always on", 409)))).rejects.toThrow("always on");
  });
});

describe("Core's restart", () => {
  /** Asks with a clock that jumps; `here(ms)`: the server answers then. */
  function follow(here: (ms: number) => boolean) {
    let now = 0;
    const clock = { now: () => now, wait: async (ms: number) => void (now += ms) };
    return untilBack(async () => {
      if (!here(now)) throw new Error("connection refused");
      return true;
    }, clock).then((back) => ({ back, after: now }));
  }
  it("is over once the server was away and answers again, not while it still answers", async () => {
    const r = await follow((ms) => ms < 2000 || ms > 6000);
    expect(r.back).toBe(true);
    expect(r.after).toBeGreaterThan(6000);
    expect(r.after).toBeLessThan(7000);
  });
  it("is over after a while when nobody saw it go, and given up when it stays away", async () => {
    expect((await follow(() => true)).after).toBeLessThan(17_000);
    expect((await follow(() => false)).back).toBe(false);
  });
});
