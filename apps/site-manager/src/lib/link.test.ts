import { describe, expect, it } from "vitest";
import { parseLink } from "./link";
import { formatBytes, plural } from "./format";

describe("Site Manager's links", () => {
  it("open the app, a page, at a server", () => {
    expect(parseLink("vesper-site-manager://open")).toEqual({ page: null, server: null });
    expect(parseLink("vesper-site-manager://devices/")).toEqual({ page: "devices", server: null });
    expect(parseLink("VESPER-SITE-MANAGER://machine?server=127.0.0.1:5555")).toEqual({ page: "machine", server: "127.0.0.1:5555" });
  });
  it("are no other app's, nor an unknown page", () => {
    expect(parseLink("vesper-oriel://open")).toBeNull();
    expect(parseLink("vesper-site-manager://nope")).toBeNull();
    expect(parseLink("pcs")).toBeNull();
  });
});

describe("sizes and counts", () => {
  it("in words", () => {
    expect([0, 999, 1500, 12_300_000, 2_000_000_000].map(formatBytes)).toEqual(["0 B", "999 B", "1.5 KB", "12 MB", "2.0 GB"]);
    expect([plural(1, "song"), plural(3, "song")]).toEqual(["1 song", "3 songs"]);
  });
});
