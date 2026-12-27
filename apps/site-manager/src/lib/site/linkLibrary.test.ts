import { describe, expect, it } from "vitest";
import type { LinkLibrary } from "$protocol";
import { DEFAULT_CHOICE, linkLibraryOptions, linkLibraryText } from "./linkLibrary";

const SITE = "00000000-0000-4000-8000-00000000000a";
const B = "00000000-0000-4000-8000-00000000000b";
const D = "00000000-0000-4000-8000-00000000000d";

const L: LinkLibrary = {
  served: SITE,
  choices: [
    { serverId: SITE, name: "Booth A", thisServer: true, online: true },
    { serverId: B, name: "Chapel", thisServer: false, online: true },
    { serverId: D, name: "Hall", thisServer: false, online: false },
  ],
};

describe("the site's media library over the link", () => {
  it("offers the default, this server and the boxes showing their own Codex", () => {
    expect(linkLibraryOptions(L)).toEqual([
      { value: DEFAULT_CHOICE, label: "Default (this server)" },
      { value: SITE, label: "This server" },
      { value: B, label: "Chapel" },
      { value: D, label: "Hall (away)" },
    ]);
  });

  it("says whose library is offered, or why none is", () => {
    expect(linkLibraryText(L)).toContain("This server's media library is offered");
    expect(linkLibraryText({ ...L, served: B })).toContain("Chapel's media library");
    expect(linkLibraryText({ ...L, served: undefined })).toBe("No media library is offered over the site's link.");
    expect(linkLibraryText({ ...L, problem: "the site's link isn't running" })).toBe("the site's link isn't running");
  });
});
