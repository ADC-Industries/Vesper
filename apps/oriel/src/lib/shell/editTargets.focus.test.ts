// The focus tracker's events: the browser sends them in the middle of Svelte's own DOM updates
// (a dialog's focused field removed sends `focusout`), where writing state throws
// `state_unsafe_mutation`. So the tracker writes nothing in the event itself, only right after.
// (These tests run on Svelte's server build, without runes' checks: they check the order.)
import { afterEach, describe, expect, it, vi } from "vitest";
import { editTargets } from "./editTargets.svelte";

/** A stand-in text field (no DOM in these tests). */
function field() {
  return {
    tagName: "TEXTAREA",
    isConnected: true,
    isContentEditable: false,
    contains: () => false,
    closest: () => null,
  } as unknown as HTMLElement;
}

describe("Edit menu focus tracker", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("notes focus events right after them, never inside them", async () => {
    const handlers = new Map<string, (e: unknown) => void>();
    const send = (type: "focusin" | "focusout", target: unknown, relatedTarget: unknown) => handlers.get(type)!({ type, target, relatedTarget });
    vi.stubGlobal("window", {
      addEventListener: (type: string, f: (e: unknown) => void) => handlers.set(type, f),
      removeEventListener: () => {},
    });
    const uninstall = editTargets.install();
    try {
      const f = field();
      send("focusin", f, null);
      expect(editTargets.field).toBeNull();
      await Promise.resolve();
      expect(editTargets.field).toBe(f);
      // The focused field removed (a dialog closing): `focusout` to nothing.
      send("focusout", f, null);
      expect(editTargets.field).toBe(f);
      await Promise.resolve();
      expect(editTargets.field).toBeNull();
      // In order: a focusout then a focusin on another field leaves the new one.
      const g = field();
      send("focusin", f, null);
      send("focusout", f, g);
      send("focusin", g, f);
      await Promise.resolve();
      expect(editTargets.field).toBe(g);
    } finally {
      uninstall();
    }
  });
});
