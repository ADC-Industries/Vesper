import { describe, expect, it } from "vitest";
import { followLink, parseLink, type LinkTarget } from "./link";

describe("parseLink", () => {
  it("reads a page link in its usual forms", () => {
    for (const url of ["vesper-oriel://site", "vesper-oriel://site/", "VESPER-ORIEL://Site", "vesper-oriel:site", "vesper-oriel:///site", " vesper-oriel://site "])
      expect(parseLink(url), url).toEqual({ route: "site", server: null });
    expect(parseLink("vesper-oriel://library")).toEqual({ route: "library", server: null });
    expect(parseLink("vesper-oriel://settings")).toEqual({ route: "settings", server: null });
  });

  it("open only brings Oriel to the front", () => {
    expect(parseLink("vesper-oriel://open")).toEqual({ route: null, server: null });
    expect(parseLink("vesper-oriel://")).toEqual({ route: null, server: null });
  });

  it("takes the server to connect to", () => {
    expect(parseLink("vesper-oriel://site?server=127.0.0.1:5555")).toEqual({ route: "site", server: "127.0.0.1:5555" });
    expect(parseLink("vesper-oriel://site/?server=192.0.2.7")).toEqual({ route: "site", server: "192.0.2.7" });
  });

  it("ignores other schemes and unknown pages", () => {
    expect(parseLink("https://example.com/site")).toBeNull();
    expect(parseLink("vesper-orielx://site")).toBeNull();
    expect(parseLink("vesper-oriel://nowhere")).toBeNull();
    expect(parseLink("vesper-oriel://site/devices")).toBeNull();
    expect(parseLink("not a link")).toBeNull();
  });
});

describe("followLink", () => {
  function target(connected: boolean, busy = false) {
    const log: string[] = [];
    const t: LinkTarget = {
      connected: () => connected,
      busy: () => busy,
      connect: async (a) => void log.push(`connect ${a}`),
      setHash: (h) => void log.push(`hash ${h}`),
    };
    return { t, log };
  }

  it("connected: opens the page", async () => {
    const { t, log } = target(true);
    expect(await followLink("vesper-oriel://site", t)).toBe(true);
    expect(log).toEqual(["hash #/site"]);
  });

  it("not connected: the page, then the server on this PC", async () => {
    const { t, log } = target(false);
    await followLink("vesper-oriel://site", t);
    expect(log).toEqual(["hash #/site", "connect 127.0.0.1:5555"]);
  });

  it("not connected, with a server: that server", async () => {
    const { t, log } = target(false);
    await followLink("vesper-oriel://site?server=192.0.2.7:5555", t);
    expect(log).toEqual(["hash #/site", "connect 192.0.2.7:5555"]);
  });

  it("while connecting or pairing: only the page (opened once connected)", async () => {
    const { t, log } = target(false, true);
    await followLink("vesper-oriel://site", t);
    expect(log).toEqual(["hash #/site"]);
  });

  it("open and unknown links change nothing", async () => {
    const { t, log } = target(false);
    expect(await followLink("vesper-oriel://open", t)).toBe(true);
    expect(await followLink("vesper-oriel://nowhere", t)).toBe(false);
    expect(log).toEqual([]);
  });
});
