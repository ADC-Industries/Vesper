import { describe, expect, it } from "vitest";
import { codexViaText, offSite } from "./codexVia";

describe("the way a show box reaches its Codex", () => {
  it("says one way for both when they agree", () => {
    expect(codexViaText({ reachable: true, docsVia: "lan", mediaVia: "lan" })).toBe("Documents and media come on the site's network.");
    expect(codexViaText({ reachable: true, docsVia: "link", mediaVia: "link" })).toBe("Documents and media come over the site's link.");
  });

  it("says each way when they differ, and why media stay on the network", () => {
    const note = "Media come only on the site's network: the site's link carries another Codex's media library";
    expect(codexViaText({ reachable: true, docsVia: "link", mediaNote: note })).toBe(`Documents come over the site's link. ${note}.`);
    expect(codexViaText({ reachable: true, docsVia: "link", mediaVia: "lan" })).toBe("Documents come over the site's link; media come on the site's network.");
  });

  it("says nothing before the Codex was reached; documents only while it answers", () => {
    expect(codexViaText({ reachable: false })).toBeNull();
    expect(codexViaText({ reachable: false, docsVia: "link", mediaVia: "link" })).toBe("Media come over the site's link.");
  });

  it("is off site when anything takes the link", () => {
    expect(offSite({ docsVia: "link" })).toBe(true);
    expect(offSite({ docsVia: "lan", mediaVia: "lan" })).toBe(false);
  });
});
