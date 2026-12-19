import { describe, expect, test } from "vitest";
import type { WaitingUpdate } from "$protocol";
import { POLL_ASKING_MS, POLL_MS, POLL_NO_LAUNCHER_MS, UpdateWaiting, asks, text, title, unsavedText } from "./updateWaiting";

const W: WaitingUpdate = { to: "0.5.8", since: "2026-12-18T10:00:00Z", later: false, closing: false, asking: false };

/** A fake desktop shell over a fake Launcher's waiting update; `calls` lists what was asked. */
function shell(start: WaitingUpdate | null, launcher = true) {
  let w = start;
  const calls: string[] = [];
  const invoke = async <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    calls.push(args ? `${cmd}:${String(args.answer)}` : cmd);
    if (!launcher) throw new Error("the Vesper Launcher doesn't answer");
    if (cmd === "launcher_waiting") return w as T;
    if (!w) return null as T;
    const a = args?.answer;
    if (a === "asking") w = { ...w, asking: true };
    if (a === "later") w = { ...w, later: true, asking: false };
    if (a === "closeAndUpdate") w = { ...w, closing: true, later: false };
    return w as T;
  };
  return { invoke: invoke as never, calls, set: (x: WaitingUpdate | null) => (w = x) };
}

describe("Oriel's update waiting until Oriel is closed", () => {
  test("the question's words", () => {
    expect(title()).toBe("Vesper Oriel is open. Close it and update now?");
    expect(text("0.5.8")).toBe("Version 0.5.8 is ready. Vesper Oriel closes, updates and opens again by itself.");
    expect(asks(W)).toBe(true);
    expect(asks({ ...W, later: true })).toBe(false);
    expect(asks({ ...W, closing: true })).toBe(false);
    expect(asks(null)).toBe(false);
  });

  test("Oriel asks itself and says so while it does, so the tray doesn't ask too", async () => {
    const s = shell(null);
    const seen: (WaitingUpdate | null)[] = [];
    const u = new UpdateWaiting(s.invoke, (w) => seen.push(w));
    expect(await u.tick()).toBe(POLL_MS);
    expect(u.current).toBeNull();
    s.set(W);
    expect(await u.tick()).toBe(POLL_ASKING_MS);
    expect(u.current?.asking).toBe(true);
    expect(await u.tick()).toBe(POLL_ASKING_MS);
    expect(s.calls).toEqual(["launcher_waiting", "launcher_waiting", "launcher_waiting_answer:asking", "launcher_waiting_answer:asking"]);
    expect(seen.at(-1)?.to).toBe("0.5.8");
  });

  test("Later: not asked again (no loop); started again, asked again", async () => {
    const s = shell(W);
    const u = new UpdateWaiting(s.invoke);
    await u.tick();
    await u.answer("later");
    expect(asks(u.current)).toBe(false);
    expect(await u.tick()).toBe(POLL_MS);
    expect(s.calls.at(-1)).toBe("launcher_waiting");
    expect(asks(u.current)).toBe(false);
    // The update started again (the window's or the site's Update): asked again.
    s.set(W);
    expect(await u.tick()).toBe(POLL_ASKING_MS);
    expect(asks(u.current)).toBe(true);
  });

  test("Close and update answers the Launcher (the shell then closes Oriel)", async () => {
    const s = shell(W);
    const u = new UpdateWaiting(s.invoke);
    await u.tick();
    await u.answer("closeAndUpdate");
    expect(s.calls.at(-1)).toBe("launcher_waiting_answer:closeAndUpdate");
    expect(u.current?.closing).toBe(true);
    expect(asks(u.current)).toBe(false);
  });

  test("Close and update saves the Reflow typing first, then closes (bug run 8 R3)", async () => {
    const s = shell(W);
    const u = new UpdateWaiting(s.invoke);
    await u.tick();
    const saved: string[] = [];
    expect(await u.answer("closeAndUpdate", async () => (saved.push("flush"), "saved"))).toBeNull();
    expect(saved).toEqual(["flush"]);
    expect(s.calls.at(-1)).toBe("launcher_waiting_answer:closeAndUpdate");
  });

  test("Close and update with typing that can't be saved says so and doesn't close (bug run 8 R3)", async () => {
    for (const status of ["offline", "locked", "conflict", "saving"] as const) {
      const s = shell(W);
      const u = new UpdateWaiting(s.invoke);
      await u.tick();
      const before = s.calls.length;
      const why = await u.answer("closeAndUpdate", async () => status);
      expect(why).toBe(unsavedText(status));
      expect(why).toMatch(/^Your typing in Reflow/);
      // Not answered: the Launcher doesn't close Oriel, the question (and Later) stays.
      expect(s.calls.slice(before)).toEqual([]);
      expect(asks(u.current)).toBe(true);
      expect(await u.answer("later")).toBeNull();
      expect(asks(u.current)).toBe(false);
    }
    expect(unsavedText("offline")).toBe("Your typing in Reflow isn't saved yet: the server can't be reached. Oriel stays open until it is saved.");
    expect(unsavedText("saved")).toBeNull();
  });

  test("no Launcher on this PC: nothing waits, asked again much later", async () => {
    const u = new UpdateWaiting(shell(W, false).invoke);
    expect(await u.tick()).toBe(POLL_NO_LAUNCHER_MS);
    expect(u.current).toBeNull();
  });
});
