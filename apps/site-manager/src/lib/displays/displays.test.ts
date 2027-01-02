import { describe, expect, it, vi } from "vitest";
import type { MosaicBox, MosaicState } from "$protocol";
import type { SiteAdmin, SiteHost } from "@vesper/client/site";
import { addressDraft, addressNote, boxProduct, boxSiteText, boxSummary, notReached } from "./displays";
import { DisplaysState } from "./displays.svelte";

const box = (over: Partial<MosaicBox> = {}): MosaicBox => ({ machine: "aa11", name: "Lobby PC", reachable: true, screens: [{}, {}], version: "0.4.17", address: "192.0.2.40", addressFrom: "site", ...over }) as MosaicBox;

describe("a display machine under Devices", () => {
  it("in a line, and its program", () => {
    expect(boxSummary(box())).toBe("Display machine · 2 screens");
    expect(boxSummary(box({ reachable: false, problem: "no answer" }))).toBe("Display machine: no answer");
    expect(boxSummary(box({ reachable: false, problem: undefined }))).toBe("Display machine: not reached yet");
    expect(boxProduct(box())).toBe("Vesper Mosaic 0.4.17");
    expect(boxProduct(box({ viaSite: true, version: undefined }))).toBe("Display driven through the site");
  });

  it("says where its address came from; only one set by hand fills the field", () => {
    expect(addressNote(box())).toContain("the site sees");
    expect(addressNote(box({ addressFrom: "admin" }))).toContain("set here");
    expect(addressDraft(box())).toBe("");
    expect(addressDraft(box({ addressFrom: "admin", address: "192.0.2.41" }))).toBe("192.0.2.41");
  });

  it("lists the machines never reached", () => {
    const state = { boxes: [box(), box({ machine: "bb22", reachable: false, screens: [] }), box({ machine: "cc33", reachable: false }), box({ machine: "dd44", viaSite: true, reachable: false, screens: [] })] } as unknown as MosaicState;
    expect(notReached(state).map((b) => b.machine)).toEqual(["bb22"]);
    expect(notReached(null)).toEqual([]);
  });

  it("says what its IDN Node did with its sites", () => {
    expect(boxSiteText(box())).toBeNull();
    expect(boxSiteText(box({ otherSites: ["North Campus"] }))).toBe("Also remembers North Campus.");
  });

  it("sets an address as an admin, and keeps what the server answered", async () => {
    const after = { boxes: [box({ addressFrom: "admin", address: "192.0.2.50" })] } as unknown as MosaicState;
    const request = vi.fn(async () => after);
    const rest = { request };
    const d = new DisplaysState({ rest: () => rest, has: () => true } as unknown as SiteHost, { admin: (_: string, fn: () => Promise<unknown>) => fn() } as unknown as SiteAdmin);
    expect(await d.setAddress("aa11", " 192.0.2.50 ")).toBe(true);
    expect(request).toHaveBeenCalledWith("PUT", "/mosaic/boxes/aa11", { address: "192.0.2.50" });
    expect(d.of("aa11")?.address).toBe("192.0.2.50");
  });
});
