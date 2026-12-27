import { describe, expect, it } from "vitest";
import { keysKeptText } from "./sitePage.svelte";

describe("a PC renamed with keys that kept their old names", () => {
  it("says which, and that they go on working", () => {
    expect(keysKeptText("Booth PC", ["key-2: the key was revoked"])).toBe(
      "Booth PC is renamed, but one of its keys keeps the old name (key-2: the key was revoked). The keys go on working.",
    );
    expect(keysKeptText("Booth PC", ["key-2: a", "key-3: b"])).toContain("2 of its keys keep the old name (key-2: a; key-3: b)");
  });
});
