import { describe, expect, it, vi } from "vitest";
import { Unsaved, type Guard } from "./unsaved.svelte";

function guard(over: Partial<Guard> & { isDirty?: boolean } = {}) {
  const g = {
    isDirty: over.isDirty ?? true,
    what: () => "The test form",
    dirty: () => g.isDirty,
    save: vi.fn(async () => ((g.isDirty = false), true)),
    discard: vi.fn(() => (g.isDirty = false)),
  };
  if (over.save) g.save = vi.fn(over.save);
  return g;
}

describe("unsaved changes", () => {
  it("goes at once when nothing is unsaved", () => {
    const u = new Unsaved();
    u.register(guard({ isDirty: false }));
    const go = vi.fn();
    u.leave(go);
    expect(go).toHaveBeenCalledOnce();
    expect(u.asking).toBeNull();
  });

  it("asks first, and Cancel stays", () => {
    const u = new Unsaved();
    const g = guard();
    u.register(g);
    const go = vi.fn();
    u.leave(go);
    expect(go).not.toHaveBeenCalled();
    expect(u.asking?.guard.what()).toBe("The test form");
    u.cancel();
    expect(u.asking).toBeNull();
    expect(go).not.toHaveBeenCalled();
    expect(g.discard).not.toHaveBeenCalled();
  });

  it("Discard drops the changes and goes", () => {
    const u = new Unsaved();
    const g = guard();
    u.register(g);
    const go = vi.fn();
    u.leave(go);
    u.discard();
    expect(g.discard).toHaveBeenCalledOnce();
    expect(go).toHaveBeenCalledOnce();
  });

  it("Save goes once saved; a failed save stays", async () => {
    const u = new Unsaved();
    const g = guard();
    u.register(g);
    const go = vi.fn();
    u.leave(go);
    await u.save();
    expect(g.save).toHaveBeenCalledOnce();
    expect(go).toHaveBeenCalledOnce();

    const bad = guard({ save: async () => false });
    const u2 = new Unsaved();
    u2.register(bad);
    const go2 = vi.fn();
    u2.leave(go2);
    await u2.save();
    expect(go2).not.toHaveBeenCalled();
    expect(u2.asking).toBeNull();

    const thrown = guard({ save: async () => Promise.reject(new Error("x")) });
    const u3 = new Unsaved();
    u3.register(thrown);
    const go3 = vi.fn();
    u3.leave(go3);
    await u3.save();
    expect(go3).not.toHaveBeenCalled();
  });

  it("forgets a guard removed (its form went)", () => {
    const u = new Unsaved();
    const off = u.register(guard());
    off();
    const go = vi.fn();
    u.leave(go);
    expect(go).toHaveBeenCalledOnce();
  });
});
