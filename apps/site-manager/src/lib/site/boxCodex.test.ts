import { describe, expect, it } from "vitest";
import type { SiteCodex } from "$protocol";
import { boxCodexState, codexOptions } from "./boxCodex";

const SITE = "00000000-0000-4000-8000-00000000000a";
const B = "00000000-0000-4000-8000-00000000000b";
const C = "00000000-0000-4000-8000-00000000000c";
const D = "00000000-0000-4000-8000-00000000000d";

function codex(serverId: string, name: string, extra: Partial<SiteCodex> = {}): SiteCodex {
  return { serverId, name, addresses: [], siteServer: false, thisServer: false, online: true, ...extra };
}

const CODEXES = [codex(SITE, "Booth A", { siteServer: true, thisServer: true }), codex(B, "Chapel"), codex(D, "Hall", { online: false })];

describe("a box's Codex", () => {
  it("offers the site server's, its own and every other box's Codex", () => {
    expect(codexOptions({ serverId: C, codex: SITE, online: true }, CODEXES)).toEqual([
      { value: SITE, label: "Site server's Codex" },
      { value: C, label: "Its own Codex" },
      { value: B, label: "Chapel's Codex" },
      { value: D, label: "Hall's Codex (away)" },
    ]);
    // A box showing its own is listed once, as "its own".
    expect(codexOptions({ serverId: B, codex: B, online: true }, CODEXES).map((o) => o.label)).toEqual([
      "Site server's Codex",
      "Its own Codex",
      "Hall's Codex (away)",
    ]);
    // The one set stays a choice when the site doesn't list it now.
    const gone = "00000000-0000-4000-8000-0000000000ee";
    expect(codexOptions({ serverId: C, codex: gone, online: true }, CODEXES).at(-1)).toEqual({ value: gone, label: "A Codex not in the site now" });
  });

  it("says what the box shows, that the Codex it shows is away, or that it is switching", () => {
    expect(boxCodexState({ serverId: C, codex: C, shows: C, online: true }, CODEXES)).toEqual({ text: "Shows its own Codex", pending: false });
    expect(boxCodexState({ serverId: C, codex: SITE, shows: SITE, online: false }, CODEXES)).toEqual({ text: "Shows the site server's Codex", pending: false });
    expect(boxCodexState({ serverId: C, codex: B, shows: B, online: true }, CODEXES)).toEqual({ text: "Shows Chapel's Codex", pending: false });
    expect(boxCodexState({ serverId: C, codex: D, shows: D, online: true }, CODEXES)).toEqual({ text: "Hall is away: shows its last copy", pending: true });
    expect(boxCodexState({ serverId: C, codex: B, shows: SITE, online: true }, CODEXES)).toEqual({ text: "Switching…", pending: true });
    expect(boxCodexState({ serverId: C, codex: SITE, shows: C, online: false }, CODEXES)).toEqual({ text: "Switches when it's back online", pending: true });
  });
});
