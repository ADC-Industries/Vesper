// The Services tab's state on a stand-in for the Launcher's local API (synthetic data): the
// questions, the admin password asked only when it is wanted, and a server that doesn't answer.

import { describe, expect, it, vi } from "vitest";
import type { ServerServices, ServiceStatus } from "$protocol";
import { LauncherApi, type Fetch } from "./api";
import { ServicesState, WRONG_PASSWORD } from "./services.svelte";

const cantor = (over: Partial<ServiceStatus> = {}): ServiceStatus => ({ id: "cantor", name: "Cantor", about: "The sound desk", enabled: true, state: "running", uses: [], offMeans: "The room has no sound from this desk.", restarts: 0, ...over });
const answer = (s: ServiceStatus): ServerServices => ({ server: "Booth PC", reachable: true, at: "2026-12-30T10:00:00Z", services: [s] });
const refused = (code: string, more = {}) => ({ error: { code, message: code, ...more } });

/** A Launcher that answers changes with `answers` in turn; records what it was sent. */
function launcher(answers: [number, unknown][]) {
  const sent: { call: string; body: Record<string, unknown> }[] = [];
  const fetcher: Fetch = async (url, init) => {
    if (!init || init.method === "GET") return new Response(JSON.stringify(answer(cantor())));
    sent.push({ call: `${init.method} ${url.replace("/launcher/v1", "")}`, body: JSON.parse(String(init.body)) });
    const [status, data] = answers.shift() ?? [500, refused("internal")];
    return new Response(JSON.stringify(data), { status });
  };
  return { sent, st: new ServicesState(new LauncherApi("", fetcher)) };
}
const settled = () => new Promise((r) => setTimeout(r, 0));

describe("the Launcher's Services tab", () => {
  it("doesn't ask for a password when the change goes through without one", async () => {
    const { st, sent } = launcher([[200, answer(cantor({ enabled: false, state: "off" }))]]);
    const done = st.change(cantor(), "off");
    expect(st.question?.step).toBe("free");
    st.reply(true);
    await done;
    expect(st.asking).toBeNull();
    expect(sent).toEqual([{ call: "PUT /services/cantor", body: { enabled: false } }]);
    expect(st.data?.services[0]!.enabled).toBe(false);
  });

  it("asks for it once it is wanted, again when it was wrong, and keeps it while the tab is open", async () => {
    const { st, sent } = launcher([[403, refused("forbidden")], [403, refused("forbidden")], [200, answer(cantor())], [200, answer(cantor())]]);
    const done = st.change(cantor({ enabled: false, state: "off" }), "on");
    await settled();
    expect(st.asking).toEqual({ error: null });
    st.give("blue lamp");
    await settled();
    expect(st.asking).toEqual({ error: WRONG_PASSWORD });
    st.give("blue lantern");
    await done;
    await st.change(cantor({ enabled: false, state: "off" }), "on");
    expect(sent.map((x) => x.body.password)).toEqual([undefined, "blue lamp", "blue lantern", "blue lantern"]);
    // Closed, then opened again: forgotten.
    st.close();
    void st.change(cantor({ enabled: false, state: "off" }), "on");
    await settled();
    expect(sent.at(-1)!.body).toEqual({ enabled: true });
  });

  it("does nothing when the password is cancelled", async () => {
    const { st, sent } = launcher([[403, refused("forbidden")]]);
    const done = st.change(cantor({ enabled: false, state: "off" }), "on");
    await settled();
    st.give(null);
    await done;
    expect(sent).toHaveLength(1);
    expect([st.failed, st.busy, st.asking]).toEqual([null, null, null]);
  });

  it("asks from the first step again when somebody came in between, with the password kept", async () => {
    const { st, sent } = launcher([[403, refused("forbidden")], [409, refused("liveShow", { live: ["Cantor | Live on Sound PC"] })], [200, answer(cantor())]]);
    const done = st.change(cantor(), "restart");
    st.reply(true);
    await settled();
    st.give("blue lantern");
    await settled();
    expect(st.question).toMatchObject({ step: "inUse", uses: ["Cantor | Live on Sound PC"] });
    st.reply(true);
    await settled();
    expect(st.question?.step).toBe("last");
    st.reply(true);
    await done;
    expect(sent.at(-1)).toEqual({ call: "POST /services/cantor/restart", body: { confirm: true, password: "blue lantern" } });
  });

  it("waits quietly for a server whose Core restarts", async () => {
    vi.useFakeTimers();
    try {
      const core = cantor({ id: "core", name: "Core" });
      let away = false;
      const st = new ServicesState(new LauncherApi("", async () => {
        if (away) return new Response(JSON.stringify(refused("unavailable")), { status: 503 });
        return new Response(JSON.stringify(answer(core)));
      }));
      const done = st.change(core, "restart");
      st.reply(true);
      await vi.advanceTimersByTimeAsync(100);
      expect(st.restarting).toBe(true);
      away = true;
      await vi.advanceTimersByTimeAsync(3000);
      await st.load();
      expect([st.restarting, st.silent, st.failed]).toEqual([true, false, null]);
      away = false;
      await vi.advanceTimersByTimeAsync(1000);
      await done;
      expect([st.restarting, st.silent]).toEqual([false, false]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("says why a change didn't happen, and that the server doesn't answer", async () => {
    const { st } = launcher([[503, { error: { code: "unavailable", message: "The server on this PC doesn't answer" } }]]);
    await st.change(cantor({ enabled: false, state: "off" }), "on");
    expect(st.failed).toBe("The server on this PC doesn't answer");
    const down = new ServicesState(new LauncherApi("", async () => { throw new TypeError("connection refused"); }));
    await down.load();
    expect([down.silent, down.data]).toEqual([true, null]);
  });
});
