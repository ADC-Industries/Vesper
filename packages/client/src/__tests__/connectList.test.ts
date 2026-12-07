import { describe, expect, it } from "vitest";
import { groupServers, isLinked, type HeldKeys, type ListedServer } from "../connectList";

const srv = (id: string, name: string, extra: Partial<ListedServer> = {}): ListedServer => ({
  id,
  name,
  baseUrl: `http://192.0.2.${id.length}:5555`,
  version: "0.4.1",
  ...extra,
});

function keys(servers: string[], sites: string[] = []): HeldKeys {
  return {
    token: (id) => (servers.includes(id) ? `key-${id}` : null),
    siteToken: (site) => (sites.includes(site) ? `site-${site}` : null),
  };
}

describe("connect screen groups", () => {
  it("this PC, linked (own key or site key) and not linked", () => {
    const local = srv("here", "Booth PC", { baseUrl: "http://127.0.0.1:5555" });
    const found = [
      srv("chapel", "Chapel Box"),
      srv("lobby", "Lobby Box", { siteId: "aaaa000011112222" }),
      srv("annex", "Annex Box", { siteId: "ffff000011112222" }),
      srv("hall", "Fellowship Hall"),
    ];
    const g = groupServers(local, found, null, keys(["chapel"], ["aaaa000011112222"]));
    expect(g.local?.id).toBe("here");
    expect(g.linked.map((s) => s.name)).toEqual(["Chapel Box", "Lobby Box"]);
    expect(g.unlinked.map((s) => s.name)).toEqual(["Annex Box", "Fellowship Hall"]);
  });

  it("the server on this PC is listed once, at the top, even when also found and linked", () => {
    const local = srv("here", "Booth PC", { baseUrl: "http://127.0.0.1:5555" });
    const g = groupServers(local, [srv("here", "Booth PC"), srv("hall", "Fellowship Hall")], { id: "here", name: "Booth PC", baseUrl: "http://127.0.0.1:5555" }, keys(["here"]));
    expect(g.local?.id).toBe("here");
    expect(g.linked).toEqual([]);
    expect(g.unlinked.map((s) => s.id)).toEqual(["hall"]);
  });

  it("the last server, linked but not seen on the network, is listed as remembered", () => {
    const g = groupServers(null, [], { id: "far", name: "Remote Campus", baseUrl: "http://198.51.100.4:5555" }, keys(["far"]));
    expect(g.linked).toEqual([expect.objectContaining({ id: "far", baseUrl: "http://198.51.100.4:5555", remembered: true })]);
    // Without a key (forgotten, revoked), it isn't listed as linked.
    expect(groupServers(null, [], { id: "far", name: "Remote Campus", baseUrl: "http://198.51.100.4:5555" }, keys([])).linked).toEqual([]);
  });

  it("a server seen twice (two addresses) is listed once", () => {
    const g = groupServers(null, [srv("hall", "Fellowship Hall"), srv("hall", "Fellowship Hall", { baseUrl: "http://198.51.100.9:5555" })], null, keys([]));
    expect(g.unlinked).toHaveLength(1);
  });

  it("nothing found: empty groups", () => {
    expect(groupServers(null, [], null, keys([]))).toEqual({ local: null, linked: [], unlinked: [] });
  });

  it("linked by its own key or its site's", () => {
    expect(isLinked({ id: "a" }, keys(["a"]))).toBe(true);
    expect(isLinked({ id: "a", siteId: "s1" }, keys([], ["s1"]))).toBe(true);
    expect(isLinked({ id: "a", siteId: "s2" }, keys([], ["s1"]))).toBe(false);
    expect(isLinked({ id: "a" }, keys([], ["s1"]))).toBe(false);
  });
});
