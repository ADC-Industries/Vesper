// Shots of the desktop app's start (see scripts/shots.mjs for `ctx`), in tabs of the same
// browser context with a stand-in for the desktop shell (`__TAURI_INTERNALS__`):
// - the connect screen's three groups: the server on this PC (127.0.0.1:5555, answered here by
//   the browser's request routing), the servers this computer is linked with (a key of its own,
//   or its site's) and the ones on the network it isn't linked with yet (mDNS, from the stand-in);
// - a `vesper-oriel://library?server=…` link Oriel was started with: it connects and opens the Library;
// - the browser build's address for the Library (`/#/library`).
// Every server is made up; nothing connects to them.

const SITE_LINKED = "aaaa000011112222";
const SERVERS = {
  "127.0.0.1:5555": { id: "booth-pc", name: "Booth PC", version: "0.4.1" },
  "192.0.2.21:5555": { id: "chapel-box", name: "Chapel Box", version: "0.4.1" },
  "192.0.2.22:5555": { id: "lobby-box", name: "Lobby Display", version: "0.4.1", siteId: SITE_LINKED },
  "192.0.2.23:5555": { id: "annex-box", name: "Annex Box", version: "0.4.0", siteId: "bbbb000011112222" },
  "192.0.2.24:5555": { id: "hall-box", name: "Fellowship Hall", version: "0.4.1" },
};
const SITE_NAMES = { "192.0.2.22:5555": "Riverside Campus", "192.0.2.23:5555": "Hillcrest Annex" };

/** A tab with the desktop shell's stand-in; `link`: the link Oriel was started with. */
async function desktopTab(page, link) {
  const tab = await page.context().newPage();
  const found = Object.entries(SERVERS)
    .filter(([addr]) => !addr.startsWith("127."))
    .map(([addr, s]) => ({ id: s.id, name: s.name, site: SITE_NAMES[addr] ?? null, version: s.version, protocolVersion: 1, baseUrl: `http://${addr}` }));
  await tab.addInitScript(
    ({ found, link }) => {
      let launch = link;
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
        transformCallback: () => 0,
        invoke: async (cmd) => {
          if (cmd === "discover_servers") return found;
          if (cmd === "launch_link") return [launch, (launch = null)][0];
          if (cmd === "plugin:event|listen") return 1;
          if (cmd === "downloads_list") return [];
          throw new Error(`${cmd}: not in the shots`);
        },
      };
    },
    { found, link },
  );
  // The made-up servers answer `GET /api/v1/server` (no key).
  await tab.route(/^http:\/\/(127\.0\.0\.1:5555|192\.0\.2\.\d+:5555)\/api\/v1\/server$/, (route) => {
    const addr = new URL(route.request().url()).host;
    const s = SERVERS[addr];
    const headers = { "access-control-allow-origin": "*", "access-control-allow-headers": "*" };
    if (route.request().method() === "OPTIONS") return route.fulfill({ status: 204, headers });
    return route.fulfill({
      status: 200,
      headers: { ...headers, "content-type": "application/json" },
      body: JSON.stringify({ ...s, protocolVersion: 1, capabilities: [], auth: addr.startsWith("127.") ? "local" : "unpaired" }),
    });
  });
  return tab;
}

export default async function ({ page, stub, step, shotOf }) {
  const settle = async (tab, ms) => {
    await tab.waitForLoadState("networkidle").catch(() => {});
    await new Promise((r) => setTimeout(r, ms));
  };
  await step("connect screen: this PC, linked, not linked", async () => {
    const tab = await desktopTab(page, null);
    try {
      await tab.goto(stub.url + "/");
      // Keys this computer holds: Chapel Box's own, and the site key of Lobby Display's site.
      const saved = await tab.evaluate((site) => {
        const old = { last: localStorage.getItem("oriel.lastServer") };
        localStorage.setItem("oriel.token.chapel-box", "made-up-key");
        localStorage.setItem(`oriel.siteKey.${site}`, "made-up-site-key");
        localStorage.removeItem("oriel.lastServer");
        return old;
      }, SITE_LINKED);
      await tab.reload();
      await tab.getByTestId("connect-local").waitFor({ timeout: 10_000 });
      await tab.getByTestId("connect-linked").waitFor({ timeout: 10_000 });
      await settle(tab, 400);
      await shotOf(tab, "connect-groups");
      await tab.evaluate(
        ({ site, last }) => {
          localStorage.removeItem("oriel.token.chapel-box");
          localStorage.removeItem(`oriel.siteKey.${site}`);
          if (last) localStorage.setItem("oriel.lastServer", last);
        },
        { site: SITE_LINKED, last: saved.last },
      );
    } finally {
      await tab.close();
    }
  });
  await step("link vesper-oriel://library: connects and opens the Library", async () => {
    const tab = await desktopTab(page, `vesper-oriel://library?server=${new URL(stub.url).host}`);
    try {
      await tab.goto(stub.url + "/");
      await tab.getByRole("navigation", { name: "Library" }).waitFor({ timeout: 15_000 });
      await settle(tab, 600);
      await tab.mouse.move(5, 5);
      await shotOf(tab, "link-library");
    } finally {
      await tab.close();
    }
  });
  await step("browser build: /#/library", async () => {
    const tab = await page.context().newPage();
    try {
      await tab.goto(stub.url + "/#/library");
      await tab.getByRole("navigation", { name: "Library" }).waitFor({ timeout: 15_000 });
      await settle(tab, 600);
      await shotOf(tab, "link-library-browser");
    } finally {
      await tab.close();
    }
  });
}
