import { describe, expect, it } from "vitest";
import { ApiRequestError } from "../rest";
import { errorText, siteRunHereText } from "../errors";

describe("errorText", () => {
  it("says a 409 siteRunHere in plain words, naming the server and its site, and what to do instead", () => {
    const e = new ApiRequestError("siteRunHere", "this server runs the site itself", 409, null, undefined, null, null, { siteName: "Test Site", serverName: "BOX-1" });
    const t = errorText(e);
    expect(t).toContain("BOX-1 runs the site “Test Site” itself");
    expect(t).toContain("no other server's site to leave");
    expect(t).toContain("Join that site");
    expect(t).toContain("other machines leave or are removed first");
  });

  it("is the very sentence the server and the Launcher say (protocol::site_run_here_message's test)", () => {
    expect(siteRunHereText({ siteName: "Test Site", serverName: "BOX-1" }, "")).toBe(
      "BOX-1 runs the site “Test Site” itself, so there is no other server's site to leave. To make it part of another server's site, use “Join that site” under This server in Vesper Site Manager ▸ Security (this site's other machines leave or are removed first).",
    );
  });

  it("keeps the server's own words when the site isn't named", () => {
    expect(siteRunHereText(null, "the server's words")).toBe("the server's words");
    expect(errorText(new ApiRequestError("siteRunHere", "the server's words", 409))).toBe("the server's words");
  });

  it("gives other errors' messages as they are", () => {
    expect(errorText(new ApiRequestError("conflict", "something else", 409))).toBe("something else");
  });
});
