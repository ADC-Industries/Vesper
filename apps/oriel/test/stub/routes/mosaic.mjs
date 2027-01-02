// Stub routes of the display boxes, for Screens ▸ Displays and Channels (see server.mjs's header for the interface): Vesper Mosaic on the
// synthetic site of routes/site.mjs, every box running Vesper Mosaic. "Lobby Display"
// (fp-lobby) is a display box with three screens (two follow the "Lobby" channel, one shows a
// camera), "Side Screen Node" (fp-side) is offline with its last-known screen (a feed change waiting for it). "Stage Wall Node"
// (fp-stagewall) drives four screens that make the 2 × 2 "Stage wall" following the "Main"
// channel, in step. "Foyer Display" (fp-foyer) is an older box (no logo kept, a note; display
// power with a weekly schedule and an HDMI-CEC device for its screen, D10; a screen's sound,
// S1). "Nursery TV" (fp-nursery) is an Android display driven through the site (`viaSite`): a
// source, identify and a test pattern only. Two channels. Names and sources are made up.
//
// Stub control (not part of the API): `POST /api/v1/__stub/mosaic {"reset": true}`;
// `{"boxGone": "fp-stagewall"}` takes a display box out of the list (removed from the site): its
// wall keeps its cells, as the server does, and the designer shows them "(not listed now)";
// `{"neverReached": true}` adds a display box the server never reached (no screens known).

const settings = () => ({ fit: "fit", rotation: 0, overscan: 0, fallback: "logo", fallbackAfterSeconds: 5 });
const HUE = { "BOOTH-PC (Cam 1 Wide)": 205, "STREAM-PC (Program)": 280, "BOOTH-PC (Cam 2 Pulpit)": 28 };

function initial() {
  const scr = (number, name, feed, showing, status, extra = {}) => ({ number, name, width: 1920, height: 1080, feed, showing, settings: settings(), status, ...extra });
  return {
    managed: true,
    logo: { hash: "5e1f0a2b", width: 1200, height: 400 },
    machines: [
      { machine: "fp-hall", name: "Hall Mini PC", health: "online" },
      { machine: "fp-office", name: "Office PC", health: "online" },
    ],
    channels: [
      { id: "ch-lobby", name: "Lobby", source: "STREAM-PC (Program)", screens: 2, router: "SITE-SERVER (Channel Lobby)" },
      { id: "ch-main", name: "Main", source: "BOOTH-PC (Cam 1 Wide)", screens: 4, router: "SITE-SERVER (Channel Main)" },
    ],
    walls: [
      {
        id: "wall-stage",
        name: "Stage wall",
        rows: 2,
        columns: 2,
        bezelMm: [3.5, 3.5],
        screenMm: [1209, 680],
        feed: { kind: "channel", channel: "ch-main" },
        cells: [0, 1, 2, 3].map((i) => ({ row: Math.floor(i / 2), column: i % 2, machine: "fp-stagewall", screen: i + 1 })),
        status: "showing",
        synced: true,
        delayMs: 42,
        lateRecently: 0,
      },
    ],
    boxes: [
      {
        machine: "fp-lobby",
        name: "Lobby Display",
        health: "needsAttention",
        address: "192.0.2.61",
        addressFrom: "site",
        version: "0.2.0",
        launcherMachine: "machine-lobby",
        capabilities: ["walls", "sync"],
        logoState: "onBox",
        reachable: true,
        screens: [
          // Lane screens: HDMI-1 and HDMI-2 kept in step in "Front" (a 1 × 1 wall each in its group).
          scr(1, "HDMI-1", { kind: "channel", channel: "ch-lobby" }, "STREAM-PC (Program)", "showing", {
            settings: { ...settings(), stepGroup: "Front" },
            sync: { group: "step:Front", mode: "auto", delayMs: 66, late: 1, lateRecently: 0 },
          }),
          scr(2, "HDMI-2", { kind: "channel", channel: "ch-lobby" }, "STREAM-PC (Program)", "showing", { settings: { ...settings(), rotation: 90, stepGroup: "Front" } }),
          scr(3, "DP-1", { kind: "source", source: "BOOTH-PC (Cam 2 Pulpit)" }, "BOOTH-PC (Cam 2 Pulpit)", "lost", { problem: "No pictures for 4 s" }),
        ],
      },
      {
        machine: "fp-stagewall",
        name: "Stage Wall Node",
        health: "online",
        address: "192.0.2.63",
        addressFrom: "site",
        version: "0.2.0",
        launcherMachine: "machine-stagewall",
        logoState: "onBox",
        reachable: true,
        screens: ["HDMI-1", "HDMI-2", "HDMI-3", "HDMI-4"].map((name, i) => {
          const tile = { rows: 2, columns: 2, row: Math.floor(i / 2), column: i % 2, bezelMm: [3.5, 3.5], screenMm: [1209, 680], group: "wall:Stage wall" };
          return scr(i + 1, name, { kind: "channel", channel: "ch-main" }, "BOOTH-PC (Cam 1 Wide)", "showing", {
            settings: { ...settings(), tile },
            wall: "wall-stage",
            sync: { group: "wall:Stage wall", mode: "auto", delayMs: 40 + (i % 2) * 2, late: i === 3 ? 2 : 0, lateRecently: 0 },
          });
        }),
      },
      {
        machine: "fp-side",
        name: "Side Screen Node",
        health: "offline",
        address: "192.0.2.62",
        addressFrom: "admin",
        version: "0.2.0",
        launcherMachine: "machine-side",
        reachable: false,
        problem: "offline in the site",
        screens: [scr(1, "", { kind: "source", source: "BOOTH-PC (Cam 1 Wide)" }, "", "offline", { problem: "offline in the site", width: undefined, height: undefined, waiting: true })],
      },
      {
        // An older box (D3): found through its Launcher, a display mode per screen.
        machine: "fp-foyer",
        name: "Foyer Display",
        health: "online",
        address: "192.0.2.65",
        addressFrom: "site",
        version: "0.1.0",
        launcherMachine: "machine-foyer",
        // S1: it plays a screen's sound (its cards: GET …/sound/devices).
        capabilities: ["audio", "tv", "tvVolume"],
        // A 0.1.0 box keeps no media: not sent the logo (a note, R9 X2-2).
        logoState: "notKept",
        // Its service still runs with an ID of its own (R10 X1-1): driven by its fingerprint.
        // B27: back in this site by itself after a while in another it remembers.
        siteNotice: { kind: "switched", site: "Example Church", from: "Example Chapel", auto: true, text: "", at: 1800000000 },
        otherSites: ["Example Chapel"],
        note: "Its Launcher reports it as machine machine-foyer, but the box says it is machine 0b6c1e52-example: it is driven as this box alone, and its screens won't follow it if it joins the site again. Restart its service (vesper-mosaic-display) so it takes its Launcher's machine ID.",
        reachable: true,
        screens: [
          scr(1, "Example Monitor", { kind: "channel", channel: "ch-lobby" }, "STREAM-PC (Program)", "showing", {
            connected: true,
            modes: [MODE_1080, { width: 1920, height: 1080, refreshMhz: 50000 }, { width: 1280, height: 720, refreshMhz: 60000 }],
            currentMode: MODE_1080,
            power: { on: true, state: "on", cecPresent: true, cec: true, cecDevices: ["/dev/cec0"], tv: { power: "on", was: "standby", changedAt: 1800000000, volume: 35, muted: false } },
            // D9: its channel shows the "Lobby" signage channel: the playlist as stills on the box.
            slideshow: { on: true, mark: true, channel: "Lobby", supported: true, images: 4, bytes: 3565158, pushedAt: 1795000000 },
          }),
          // D6: its source went: the logo after the hold (status `fallback`, drawn on the box).
          scr(2, "Side Monitor", { kind: "source", source: "CAM-2 (Pulpit)" }, "CAM-2 (Pulpit)", "fallback", {
            connector: "HDMI-A-2",
            connected: true,
            problem: "no picture from CAM-2 (Pulpit) for a while",
            modes: [MODE_1080],
            currentMode: MODE_1080,
          }),
        ],
        power: { supported: true, on: true, schedule: POWER_WEEK, next: { at: "2026-11-29T22:00:00-05:00", on: false } },
      },
      {
        machine: "fp-nursery",
        name: "Nursery TV",
        health: "online",
        viaSite: true,
        reachable: true,
        screens: [scr(1, "HDMI", { kind: "none" }, "", "idle", { connected: true })],
      },
    ],
  };
}

// Display power (D10): weekdays 07:30–22:00, Sunday 06:00–13:00.
const POWER_WEEK = [
  { days: [0, 1, 2, 3, 4, 5], minute: 450, on: true },
  { days: [0, 1, 2, 3, 4, 5], minute: 1320, on: false },
  { days: [6], minute: 360, on: true },
  { days: [6], minute: 780, on: false },
];

const MODE_1080 = { width: 1920, height: 1080, refreshMhz: 60000 };

// A Vesper box's sound cards (S1, `GET /mosaic/boxes/{machine}/sound/devices`): a graphics
// card's two HDMI outputs (one name, told apart) and an analog out. Made up.
const SOUND_CARDS = [
  { id: "hw:CARD=HDMI,DEV=3", name: "Example HDMI (device 3)", channels: 8, default: true },
  { id: "hw:CARD=HDMI,DEV=7", name: "Example HDMI (device 7)", channels: 8 },
  { id: "hw:CARD=Generic,DEV=0", name: "Example Analog", channels: 2 },
];

// A Vesper box's diagnostics (D8, `GET /mosaic/boxes/{machine}/diagnostics`): the box's section
// with a screen worth checking and the logo not reported, then IDN's network checks on the box
// (pending on the first ask, done on the next). Synthetic.
function boxDiagnostics(box, withIdn) {
  const screens = box.screens.map((s) =>
    s.status === "showing"
      ? { id: `screen.${s.number}`, mark: "ok", text: `Screen ${s.number} (${s.name}): receiving ${s.showing}, ${s.currentMode?.width ?? 1920}×${s.currentMode?.height ?? 1080} at 60 Hz, 60 fps.` }
      : { id: `screen.${s.number}`, mark: "warn", text: `Screen ${s.number} (${s.name}): connecting to ${s.showing || "its feed"}.`, hint: "Check the source is on and seen on the network (Network (IDN) ▸ Sources below)." },
  );
  const checks = [
    { id: "box.contact", mark: "warn", text: "The site's server last called 3 min ago.", hint: "Check the site's server runs and reaches the box (its address in Vesper Site Manager ▸ Devices, a firewall on port 5557)." },
    { id: "box.enrolled", mark: "ok", text: "In the site (fingerprint fp-foyer…)." },
    { id: "box.lan-cert", mark: "ok", text: "Site LAN certificate valid for 87 more days." },
    { id: "box.displays", mark: "ok", text: "Screens driven by KMS (no desktop)." },
    ...screens,
    { id: "box.logo", mark: "skipped", text: "The site's logo: not reported by this version." },
  ];
  const warnings = checks.filter((c) => c.mark === "warn").length;
  const r = {
    product: "vesper-mosaic-display",
    version: box.version ?? "0.2.0",
    atUnixMs: Date.now(),
    mark: warnings ? "warn" : "ok",
    headline: warnings === 1 ? "No problems; one thing is worth checking." : `No problems; ${warnings} things are worth checking.`,
    problems: 0,
    warnings,
    sections: [{ id: "displayBox", title: "Display box", mark: warnings ? "warn" : "ok", checks: [...checks.filter((c) => c.mark === "warn"), ...checks.filter((c) => c.mark !== "warn")] }],
  };
  if (!withIdn) return { ...r, idnPending: true };
  const chk = (id, title, status, explanation, fix) => ({ id, title, status, explanation, ...(fix ? { fix } : {}) });
  r.idn = {
    ran: true,
    startedUnixMs: Date.now() - 4300,
    durationMs: 4300,
    level: "warning",
    headline: "No problems; one thing is worth checking (below).",
    problems: 0,
    warnings: 1,
    groups: [
      { id: "shared_network", title: "Shared network", about: "Whether other devices on this network (phones, TVs, smart speakers) could disturb video: many of them can flood it with announcements.", status: "warning", checks: [chk("shared_network.devices", "Other devices", "warning", "14 other devices announce themselves on this network (phones, a smart TV).", "Put the AV equipment on a network of its own (a VLAN) if video stutters.")] },
      { id: "network", title: "Network", about: "Whether this machine has a working network connection IDN can use (a wired one is best) and a route for multicast.", status: "ok", checks: [chk("network.interface", "Network connection", "ok", "Wired, 1 Gbit/s (192.0.2.65).")] },
      { id: "node", title: "IDN Node", about: "Whether this machine's IDN Node (the service that joins it to the site) runs, and the Discovery Server it uses.", status: "ok", checks: [chk("node.running", "IDN Node", "ok", "Runs inside Vesper Mosaic.")] },
      { id: "discovery", title: "Sources", about: "Which cameras, screens and senders this machine can see on the network.", status: "ok", checks: [chk("discovery.sources", "Sources found", "ok", "3 sources: STREAM-PC (Program), BOOTH-PC (Cam 1 Wide), SITE-SERVER (Channel Lobby).")] },
    ],
    facts: {},
  };
  return r;
}

function thumb(source, w) {
  const hue = HUE[source] ?? 200;
  const h = Math.round((w * 9) / 16);
  const label = source.slice(source.indexOf("(") + 1, -1);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 320 180">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},40%,40%)"/><stop offset="1" stop-color="hsl(${hue},30%,12%)"/></linearGradient></defs>
<rect width="320" height="180" fill="url(#g)"/>
<rect x="24" y="40" width="272" height="70" rx="8" fill="hsl(${hue},20%,18%)" opacity="0.8"/>
<text x="160" y="84" text-anchor="middle" font-family="sans-serif" font-size="20" fill="#fff" opacity="0.85">${label}</text>
</svg>`;
}

export default function mosaicRoutes({ json, svg, apiError, push }) {
  let st = initial();
  // How often each box's diagnostics were asked for (IDN's checks are pending the first time).
  let diagAsked = {};
  const readBody = (req, fn) => {
    let b = "";
    req.on("data", (c) => (b += c));
    req.on("end", () => fn(b ? JSON.parse(b) : {}));
  };
  const counts = () => {
    for (const c of st.channels) c.screens = st.boxes.flatMap((b) => b.screens).filter((s) => s.feed.kind === "channel" && s.feed.channel === c.id).length;
    st.walls.sort((a, b) => a.name.localeCompare(b.name));
  };
  const resolve = (feed) => (feed.kind === "source" ? feed.source : feed.kind === "channel" ? (st.channels.find((c) => c.id === feed.channel)?.source ?? "") : "");
  const changed = () => {
    counts();
    push({ type: "siteChanged", parts: ["mosaic"] });
  };
  // A wall applied to its screens (the server's rules, simply): the same tile geometry and group,
  // the wall's feed; screens that left lose their tile.
  const applyWall = (w, before = []) => {
    const all = st.boxes.flatMap((b) => b.screens.map((s) => ({ b, s })));
    for (const c of before) {
      const x = all.find(({ b, s }) => b.machine === c.machine && s.number === c.screen);
      if (x && !w.cells.some((k) => k.machine === c.machine && k.screen === c.screen)) {
        delete x.s.wall;
        delete x.s.sync;
        delete x.s.settings.tile;
      }
    }
    const source = resolve(w.feed);
    let worst = w.cells.length ? "showing" : "idle";
    for (const c of w.cells) {
      const x = all.find(({ b, s }) => b.machine === c.machine && s.number === c.screen);
      if (!x) continue;
      const group = `wall:${w.name}`;
      x.s.wall = w.id;
      x.s.feed = w.feed;
      x.s.settings = { ...x.s.settings, tile: { rows: w.rows, columns: w.columns, row: c.row, column: c.column, bezelMm: w.bezelMm, ...(w.screenMm ? { screenMm: w.screenMm } : {}), group } };
      if (x.b.reachable) {
        x.s.showing = source;
        x.s.status = source ? "showing" : "idle";
        x.s.sync = source ? { group, mode: "auto", delayMs: 38, late: 0, lateRecently: 0 } : undefined;
      } else worst = "offline";
      if (x.s.status !== "showing" && worst === "showing") worst = x.s.status;
    }
    Object.assign(w, { status: worst, synced: worst === "showing", delayMs: worst === "showing" ? 38 : undefined, lateRecently: 0 });
    if (!w.cells.length) w.problem = "No screens in the wall yet";
    else delete w.problem;
  };
  const wallBody = (b) => ({
    name: (b.name ?? "").trim(),
    rows: b.rows,
    columns: b.columns,
    bezelMm: b.bezelMm ?? [0, 0],
    ...(b.screenMm ? { screenMm: b.screenMm } : {}),
    feed: b.feed ?? { kind: "none" },
    cells: (b.cells ?? []).slice().sort((x, y) => x.row - y.row || x.column - y.column),
  });
  const wallRefused = (b, id) => {
    if (!b.name) return [400, "badRequest", "name: 1 to 48 characters"];
    if (st.walls.some((w) => w.id !== id && w.name.toLowerCase() === b.name.toLowerCase())) return [409, "conflict", "a wall has that name"];
    const other = st.walls.find((w) => w.id !== id && w.cells.some((c) => b.cells.some((k) => k.machine === c.machine && k.screen === c.screen)));
    if (other) return [409, "conflict", `a screen is in the wall "${other.name}" already`];
    return null;
  };
  const findScreen = (machine, n) => st.boxes.find((b) => b.machine === machine)?.screens.find((s) => s.number === Number(n));

  return (req, res, { path, parts, query }) => {
    const m = req.method;
    if (path === "/__stub/mosaic" && m === "POST") {
      readBody(req, (b) => {
        if (b.reset) {
          st = initial();
          diagAsked = {};
        }
        if (b.boxGone) {
          st.boxes = st.boxes.filter((x) => x.machine !== b.boxGone);
          for (const w of st.walls) if (w.cells.some((c) => c.machine === b.boxGone)) Object.assign(w, { status: "offline", synced: false, delayMs: undefined, problem: "A screen's display box isn't in the site now" });
          changed();
        }
        if (b.neverReached) {
          st.boxes.push({ machine: "fp-new", name: "Balcony Display", health: "online", addressFrom: "site", launcherMachine: "machine-new", reachable: false, problem: "no address known", screens: [] });
          changed();
        }
        if (b.reset) changed();
        json(res, 200, {});
      });
      return true;
    }
    if (parts[0] !== "mosaic") return false;
    if (path === "/mosaic/logo") {
      if (m === "GET") {
        if (!st.logo) return apiError(res, 404, "notFound", "no logo"), true;
        return svg(res, `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="400" viewBox="0 0 300 100"><rect width="300" height="100" fill="#1d2433"/><circle cx="52" cy="50" r="30" fill="#e8b04a"/><text x="96" y="62" font-family="serif" font-size="34" fill="#f4efe6">Site Logo</text></svg>`), true;
      }
      if (m === "DELETE") {
        st.logo = undefined;
        for (const b of st.boxes) if (b.logoState !== "notKept") delete b.logoState;
        changed();
        res.writeHead(204).end();
        return true;
      }
      req.on("data", () => {});
      req.on("end", () => {
        st.logo = { hash: `h${Date.now()}`, width: 800, height: 400 };
        for (const b of st.boxes) if (b.reachable && !b.viaSite && b.logoState !== "notKept") b.logoState = "onBox";
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (path === "/mosaic" && m === "GET") return json(res, 200, st), true;
    if (path === "/mosaic/channels" && m === "GET") return json(res, 200, st.channels), true;
    if ((path === "/mosaic/identify" || path === "/mosaic/test-pattern") && m === "POST") {
      readBody(req, (b) => {
        if (path.endsWith("test-pattern")) for (const bx of st.boxes) if (bx.reachable) for (const s of bx.screens) s.testPattern = !!b.on;
        changed();
        res.writeHead(204).end();
      });
      return true;
    }
    if (path === "/mosaic/channels" && m === "POST") {
      readBody(req, (b) => {
        if (st.channels.some((c) => c.name.toLowerCase() === (b.name ?? "").trim().toLowerCase())) return apiError(res, 409, "conflict", "a channel has that name");
        const name = b.name.trim();
        const c = { id: `ch-${Date.now()}`, name, source: b.source ?? "", screens: 0, router: `SITE-SERVER (Channel ${name})` };
        st.channels.push(c);
        changed();
        json(res, 201, c);
      });
      return true;
    }
    if (path === "/mosaic/walls" && m === "POST") {
      readBody(req, (b) => {
        const w = { id: `wall-${Date.now()}`, ...wallBody(b) };
        const no = wallRefused(w, w.id);
        if (no) return apiError(res, ...no);
        st.walls.push(w);
        applyWall(w);
        changed();
        json(res, 201, w);
      });
      return true;
    }
    if (parts[1] === "walls" && parts[2]) {
      const w = st.walls.find((x) => x.id === parts[2]);
      if (!w) return apiError(res, 404, "notFound", "no such wall"), true;
      if (m === "DELETE") {
        applyWall({ ...w, cells: [] }, w.cells);
        st.walls = st.walls.filter((x) => x !== w);
        changed();
        res.writeHead(204).end();
        return true;
      }
      readBody(req, (b) => {
        if (parts[3] === "identify") return res.writeHead(204).end();
        const before = w.cells;
        if (parts[3] === "feed") w.feed = b;
        else {
          const nw = wallBody(b);
          const no = wallRefused(nw, w.id);
          if (no) return apiError(res, ...no);
          Object.assign(w, nw);
        }
        applyWall(w, before);
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "channels" && parts[2]) {
      const c = st.channels.find((x) => x.id === parts[2]);
      if (!c) return apiError(res, 404, "notFound", "no such channel"), true;
      if (m === "DELETE") {
        if (c.screens > 0) return apiError(res, 409, "conflict", `${c.screens} screen(s) follow this channel: give them another feed first`), true;
        st.channels = st.channels.filter((x) => x !== c);
        changed();
        res.writeHead(204).end();
        return true;
      }
      readBody(req, (b) => {
        if (b.name) {
          c.name = b.name.trim();
          c.router = `SITE-SERVER (Channel ${c.name})`;
        }
        if (b.source !== undefined) {
          c.source = b.source;
          for (const bx of st.boxes) for (const s of bx.screens) if (s.feed.kind === "channel" && s.feed.channel === c.id && bx.reachable) s.showing = c.source;
        }
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "boxes" && parts[3] === "diagnostics" && m === "GET") {
      const bx = st.boxes.find((x) => x.machine === parts[2]);
      if (!bx) return apiError(res, 404, "notFound", "no such display box"), true;
      diagAsked[bx.machine] = (diagAsked[bx.machine] ?? 0) + 1;
      return json(res, 200, boxDiagnostics(bx, diagAsked[bx.machine] > 1)), true;
    }
    if (parts[1] === "boxes" && parts[3] === "sound" && parts[4] === "devices" && m === "GET") {
      const bx = st.boxes.find((x) => x.machine === parts[2]);
      if (!bx) return apiError(res, 404, "notFound", "no such display box"), true;
      if (!bx.capabilities?.includes("audio")) return apiError(res, 409, "conflict", "update this box: its version doesn't play a screen's sound"), true;
      return json(res, 200, { devices: SOUND_CARDS }), true;
    }
    if (path === "/mosaic/power-schedule" && m === "PUT") {
      readBody(req, (b) => {
        for (const bx of st.boxes) {
          if (!b.machines.includes(bx.machine) || !bx.power) continue;
          bx.power = { supported: true, on: true, schedule: b.events, ...(b.events.length ? { next: { at: "2026-11-30T07:30:00-05:00", on: true } } : {}) };
          for (const s of bx.screens) if (s.power) Object.assign(s.power, { on: true, state: "on", manual: false });
        }
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "boxes" && (parts[3] === "power" || parts[5] === "power") && m === "POST") {
      const bx = st.boxes.find((x) => x.machine === parts[2]);
      if (!bx) return apiError(res, 404, "notFound", "no such display box"), true;
      if (!bx.power) return apiError(res, 409, "conflict", "displays are switched off and on by Vesper Mosaic boxes"), true;
      readBody(req, (b) => {
        const one = parts[5] === "power" ? Number(parts[4]) : null;
        for (const s of bx.screens) {
          if (!s.power || (one !== null && s.number !== one)) continue;
          if (b.on !== undefined) Object.assign(s.power, { on: b.on, state: b.on ? "on" : "standby", manual: one !== null });
          if (b.cec !== undefined) {
            s.power.cec = b.cec !== "off";
            if (b.cec.startsWith("/dev/")) s.power.cecSet = b.cec;
            else delete s.power.cecSet;
          }
        }
        if (one === null && b.on !== undefined) Object.assign(bx.power, { on: b.on, manual: true, manualUntil: bx.power.next?.at });
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "boxes" && parts[3] === "screens" && parts[5] === "tv" && m === "POST") {
      const s = findScreen(parts[2], parts[4]);
      if (!s?.power) return apiError(res, 404, "notFound", "no such display box or screen"), true;
      if (!s.power.cec) return apiError(res, 409, "conflict", "HDMI-CEC is off for this screen: an admin turns it on first"), true;
      readBody(req, (b) => {
        const now = Math.floor(Date.now() / 1000);
        // TV volume (IDN Beta69): the remote's keys; its volume and mute as a TV that says them.
        if (b.volume || b.mute !== undefined) {
          if (b.power === "standby") return apiError(res, 400, "badRequest", "standby goes with no input, volume or mute (a TV in standby takes no keys)");
          const tv = (s.power.tv ??= { power: "on" });
          if (b.volume) tv.volume = Math.max(0, Math.min(100, (tv.volume ?? 0) + (b.volume === "up" ? 1 : -1) * (b.steps ?? 1)));
          if (b.mute !== undefined) tv.muted = b.mute === "toggle" ? !tv.muted : b.mute;
          if (!b.power && !b.input) {
            changed();
            return json(res, 200, st);
          }
        }
        const asked = b.input ? "input" : b.power;
        const power = b.power === "standby" ? "standby" : "on";
        const was = s.power.tv?.power;
        const sound = { volume: s.power.tv?.volume, muted: s.power.tv?.muted };
        s.power.tv = { power, asked, askedAt: now, ...sound, ...(was && was !== power ? { was, changedAt: now } : { was: s.power.tv?.was, changedAt: s.power.tv?.changedAt }) };
        changed();
        json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "boxes" && parts[3] === "screens") {
      const s = findScreen(parts[2], parts[4]);
      if (!s) return apiError(res, 404, "notFound", "no such display box or screen"), true;
      const box = st.boxes.find((b) => b.machine === parts[2]);
      const what = parts[5];
      if (box.viaSite && ["settings", "mode", "slideshow"].includes(what)) return apiError(res, 409, "conflict", "this display is driven through the site: it takes a source, identify and a test pattern"), true;
      if (what === "thumbnail") {
        if (!s.showing || !box.reachable) return apiError(res, 404, "notFound", "the screen shows nothing"), true;
        return svg(res, thumb(s.showing, Math.min(640, Number(query.get("w")) || 320))), true;
      }
      readBody(req, (b) => {
        if (what === "feed") {
          if (s.wall) return apiError(res, 409, "conflict", "this screen is a tile of a wall: change the wall's feed");
          s.feed = b;
          if (!box.reachable) {
            // Kept for the box, which is away: it waits for the box (as the server does).
            s.waiting = true;
            changed();
            return json(res, 200, st);
          }
          s.showing = resolve(b);
          s.status = s.showing ? "showing" : "idle";
          delete s.problem;
        } else if (what === "settings") s.settings = { ...settings(), ...b };
        else if (what === "mode") {
          if (b.mode) s.mode = b.mode;
          else delete s.mode;
          s.currentMode = b.mode ?? s.modes?.[0];
          if (s.currentMode) [s.width, s.height] = [s.currentMode.width, s.currentMode.height];
        }
        else if (what === "test-pattern") s.testPattern = !!b.on;
        else if (what === "slideshow") {
          if (!s.slideshow) return apiError(res, 409, "conflict", "fallback slideshows are kept by Vesper Mosaic boxes");
          // O1: `mark` absent keeps the "offline" mark as it was.
          const mark = typeof b.mark === "boolean" ? b.mark : s.slideshow.mark;
          s.slideshow = b.on
            ? { on: true, mark, channel: "Lobby", supported: true, images: 4, bytes: 3565158, pushedAt: 1795000000 }
            : { on: false, mark, channel: "Lobby", supported: true, images: 0, bytes: 0 };
        }
        changed();
        if (what === "identify" || what === "test-pattern") res.writeHead(204).end();
        else json(res, 200, st);
      });
      return true;
    }
    if (parts[1] === "boxes" && parts[2] && (parts[3] === "identify" || parts[3] === "test-pattern") && m === "POST") {
      const bx = st.boxes.find((x) => x.machine === parts[2]);
      if (!bx) return apiError(res, 404, "notFound", "no such display box"), true;
      readBody(req, (b) => {
        if (parts[3] === "test-pattern") for (const s of bx.screens) s.testPattern = !!b.on;
        changed();
        res.writeHead(204).end();
      });
      return true;
    }
    if (parts[1] === "boxes" && parts[2]) {
      readBody(req, (b) => {
        const bx = st.boxes.find((x) => x.machine === parts[2]);
        if (bx && b.address !== undefined) {
          bx.address = b.address || "192.0.2.64";
          bx.addressFrom = b.address ? "admin" : "site";
        }
        changed();
        json(res, 200, st);
      });
      return true;
    }
    return false;
  };
}
