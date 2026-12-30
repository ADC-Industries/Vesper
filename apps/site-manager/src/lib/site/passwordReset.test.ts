import { describe, expect, it, vi } from "vitest";
import type { Invoke } from "@vesper/client";
import { PasswordReset } from "./passwordReset.svelte";

const host = (over: Partial<{ local: boolean; id: string }> = {}) => {
  const said: string[] = [];
  return { local: over.local ?? false, serverId: () => over.id ?? "srv-1", notice: (_l: string, t: string) => void said.push(t), said };
};
/** The desktop shell with a Launcher whose PC runs the server `id`; `fails`: its refusal. */
const shell = (id: string | null, fails?: string) => {
  const calls: [string, unknown][] = [];
  const invoke = (async (cmd: string, args?: unknown) => {
    calls.push([cmd, args]);
    if (cmd === "password_reset_server") return id;
    if (fails) throw fails;
    return null;
  }) as Invoke;
  return { calls, get: async () => invoke };
};

describe("resetting a forgotten admin password", () => {
  it("goes through this PC's Launcher when the server shown runs here", async () => {
    const h = host();
    const s = shell("srv-1");
    const direct = vi.fn();
    const r = new PasswordReset(h, direct, s.get);
    expect(r.here).toBe(false);
    await r.look();
    expect(r.here).toBe(true);
    r.open = true;
    expect(await r.reset("correct horse")).toBe(true);
    expect(s.calls.at(-1)).toEqual(["password_reset", { password: "correct horse" }]);
    expect(r.open).toBe(false);
    expect(h.said).toHaveLength(1);
    expect(direct).not.toHaveBeenCalled();
  });

  it("isn't offered for another server, without a server here, or in a browser elsewhere", async () => {
    for (const get of [shell("srv-2").get, shell(null).get, async () => null]) {
      const direct = vi.fn();
      const r = new PasswordReset(host(), direct, get);
      await r.look();
      expect(r.here).toBe(false);
      expect(await r.reset("correct horse")).toContain("own PC only");
      expect(direct).not.toHaveBeenCalled();
    }
  });

  it("is set directly in the server machine's own browser", async () => {
    const direct = vi.fn(async () => true as const);
    const r = new PasswordReset(host({ local: true }), direct, async () => null);
    expect(r.here).toBe(true);
    expect(await r.reset("correct horse")).toBe(true);
    expect(direct).toHaveBeenCalledWith("correct horse");
  });

  it("says why it didn't work, and stays open", async () => {
    const h = host();
    const r = new PasswordReset(h, vi.fn(), shell("srv-1", "the Vesper server on this PC doesn't answer: is it running?").get);
    await r.look();
    r.open = true;
    expect(await r.reset("correct horse")).toContain("doesn't answer");
    expect(r.open).toBe(true);
    expect(h.said).toEqual([]);
  });
});
