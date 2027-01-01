import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HeadphonesClient, IDN_LOST_MS, IDN_RECHECK_MS, IDN_START_MS, idnLiveWhy, idnSocketUrl, nodeRenewed, readIdnMessage, type WebPhones } from "./phones.svelte";
import { IDN_PHONES_CAPABILITY, webOnlyReason, type PhonesBackend, type PhonesStatus } from "./phonesBackend";

/** A socket the test feeds and closes. */
class FakeSocket {
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onclose: ((e: { code: number }) => void) | null = null;
  closed = false;
  constructor(readonly url: string) {}
  close() {
    this.closed = true;
  }
  text(m: unknown) {
    this.onmessage?.({ data: JSON.stringify(m) });
  }
}

/** The web-audio player, recording what it was told. */
class FakeWeb implements WebPhones {
  on = false;
  live = false;
  solo = false;
  volume = 70;
  problem: string | null = null;
  output = "";
  starts = 0;
  start() {
    this.on = true;
    this.starts++;
  }
  stop() {
    this.on = false;
  }
  dispose() {}
  setVolume(v: number) {
    this.volume = v;
  }
  resume() {}
  async setOutput(id: string) {
    this.output = id;
  }
}

/** The shell, recording what it was asked to play. */
class FakeBackend implements PhonesBackend {
  nodeError: string | null = null;
  /** The shell's Node connection (undefined: an older shell that doesn't say). */
  generation: number | undefined = undefined;
  opened: { source: string; channels: number[]; device: string; volume: number }[] = [];
  onStatus: ((s: PhonesStatus) => void) | null = null;
  closes = 0;
  volumes: number[] = [];
  async node() {
    if (this.nodeError) throw new Error(this.nodeError);
    return { via: "launcher" as const, device: "PC", generation: this.generation };
  }
  async outputs() {
    return [{ id: "", label: "default" }];
  }
  async open(source: string, channels: number[], device: string, volume: number, onStatus: (s: PhonesStatus) => void) {
    this.opened.push({ source, channels, device, volume });
    this.onStatus = onStatus;
  }
  volume(v: number) {
    this.volumes.push(v);
  }
  close() {
    this.closes++;
  }
}

const SOURCE = { type: "idnSource", source: "BOX (Cantor)", port: 5961, channels: [50, 51], solo: false };

let sockets: FakeSocket[];
let web: FakeWeb;
let backend: FakeBackend;

function client(withBackend = true, device = "hw:CARD=B,DEV=0") {
  return new HeadphonesClient({
    url: () => "http://192.0.2.10:5555/api/v1/cantor/headphones?session=s1",
    web,
    backend: withBackend ? backend : null,
    webOnly: "the browser version",
    device: () => device,
    socket: (u) => {
      const s = new FakeSocket(u);
      sockets.push(s);
      return s;
    },
  });
}

/** Lets the promises (the node, the open) settle. */
async function settle() {
  for (let i = 0; i < 5; i++) await Promise.resolve();
}

/** A client playing as IDN media, live. */
async function liveClient() {
  const c = client();
  c.start();
  await settle();
  sockets.at(-1)!.text(SOURCE);
  await settle();
  backend.onStatus!({ state: "live", via: "audio via machine", delayMs: 15.2, missing: 0 });
  return c;
}

beforeEach(() => {
  vi.useFakeTimers();
  sockets = [];
  web = new FakeWeb();
  backend = new FakeBackend();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("the headphones' fallback switch", () => {
  it("plays as web audio at once without the shell (the browser build, an older server)", () => {
    const c = client(false);
    c.start();
    expect(c.mode).toBe("web");
    expect(c.why).toBe("the browser version");
    expect(web.starts).toBe(1);
    expect(sockets).toHaveLength(0);
  });

  it("plays the desk's two channels as IDN media on the chosen device", async () => {
    const c = await liveClient();
    expect(sockets[0]!.url).toBe("ws://192.0.2.10:5555/api/v1/cantor/headphones?session=s1&format=idn");
    expect(backend.opened).toEqual([{ source: "BOX (Cantor)", channels: [50, 51], device: "hw:CARD=B,DEV=0", volume: 70 }]);
    expect(c.mode).toBe("idn");
    expect(c.live).toBe(true);
    expect(c.why).toContain("the Vesper Launcher's IDN Node");
    expect(c.why).toContain("heard 15 ms after the desk");
    // The web player was made ready in the click, and is paused.
    expect(web.starts).toBe(1);
    expect(web.on).toBe(false);
    // The same source again changes nothing; a solo is shown; the bus moved: opened again.
    sockets[0]!.text({ ...SOURCE, solo: true });
    expect(c.solo).toBe(true);
    expect(backend.opened).toHaveLength(1);
    sockets[0]!.text({ ...SOURCE, channels: [60, 61] });
    expect(backend.opened.at(-1)!.channels).toEqual([60, 61]);
    // Sound keeps coming (the shell's live about once a second): it stays.
    for (let i = 0; i < 10; i++) {
      backend.onStatus!({ state: "live" });
      vi.advanceTimersByTime(1000);
    }
    expect(c.mode).toBe("idn");
  });

  it("falls back without an IDN Node", async () => {
    backend.nodeError = "no IDN Node on this PC";
    const c = client();
    c.start();
    await settle();
    expect(c.mode).toBe("web");
    expect(c.why).toContain("No IDN Node on this PC");
    expect(web.on).toBe(true);
  });

  it("falls back when the server says the bus isn't on the network", async () => {
    const c = client();
    c.start();
    await settle();
    sockets[0]!.text({ type: "unavailable", message: "Cantor is off" });
    expect(c.mode).toBe("web");
    expect(c.why).toContain("Cantor is off");
    expect(sockets[0]!.closed).toBe(true);
  });

  it("falls back when no sound comes in time", async () => {
    const c = client();
    c.start();
    await settle();
    sockets[0]!.text(SOURCE);
    await settle();
    backend.onStatus!({ state: "connecting" });
    vi.advanceTimersByTime(IDN_START_MS - 100);
    expect(c.mode).toBe("idn");
    vi.advanceTimersByTime(200);
    expect(c.mode).toBe("web");
    expect(c.why).toContain("No sound came as IDN media");
    expect(backend.closes).toBe(1);
  });

  it("rides out a short loss but falls back after a few seconds lost", async () => {
    const c = await liveClient();
    backend.onStatus!({ state: "lost", message: "the source went away" });
    expect(c.live).toBe(false);
    vi.advanceTimersByTime(IDN_LOST_MS - 500);
    backend.onStatus!({ state: "live" });
    expect(c.mode).toBe("idn");
    backend.onStatus!({ state: "lost", message: "the source went away" });
    vi.advanceTimersByTime(1000);
    // Lost again while reconnecting: the clock goes on, not started afresh.
    backend.onStatus!({ state: "lost", message: "the source went away" });
    vi.advanceTimersByTime(IDN_LOST_MS - 900);
    expect(c.mode).toBe("web");
    expect(c.why).toContain("the source went away");
  });

  it("falls back when the sound stops while the source stays", async () => {
    const c = await liveClient();
    vi.advanceTimersByTime(IDN_LOST_MS + 10);
    expect(c.mode).toBe("web");
    expect(c.why).toContain("No IDN sound came");
  });

  it("falls back when the receiver fails or the socket closes", async () => {
    let c = await liveClient();
    backend.onStatus!({ state: "failed", message: "the headphones output didn't open" });
    expect(c.mode).toBe("web");
    expect(c.why).toContain("didn't open");
    c.stop();
    c = await liveClient();
    sockets.at(-1)!.onclose?.({ code: 1006 });
    expect(c.mode).toBe("web");
    expect(c.why).toContain("socket closed");
  });

  it("turned off and on, tries IDN media again; a late status of the last run is ignored", async () => {
    const c = await liveClient();
    const old = backend.onStatus!;
    backend.onStatus!({ state: "failed", message: "x" });
    expect(c.mode).toBe("web");
    c.stop();
    expect(c.mode).toBe(null);
    expect(web.on).toBe(false);
    c.start();
    expect(c.mode).toBe("idn");
    old({ state: "failed", message: "late" });
    expect(c.mode).toBe("idn");
    await settle();
    expect(sockets).toHaveLength(2);
  });

  it("sends the volume to both players and a new device reopens the IDN receiver", async () => {
    const c = await liveClient();
    c.setVolume(40);
    expect(web.volume).toBe(40);
    expect(backend.volumes).toEqual([40]);
    c.outputChanged();
    expect(backend.opened).toHaveLength(2);
    await c.setWebOutput("abc");
    expect(web.output).toBe("abc");
  });
});

describe("the IDN socket's messages", () => {
  it("reads idnSource and unavailable, nothing else", () => {
    expect(readIdnMessage(JSON.stringify(SOURCE))).toEqual(SOURCE);
    expect(readIdnMessage(JSON.stringify({ ...SOURCE, port: undefined }))).toEqual({ type: "idnSource", source: "BOX (Cantor)", channels: [50, 51], solo: false });
    expect(readIdnMessage(JSON.stringify({ type: "unavailable", message: "why" }))).toEqual({ type: "unavailable", message: "why" });
    expect(readIdnMessage(JSON.stringify({ ...SOURCE, channels: [1] }))).toBeNull();
    expect(readIdnMessage(JSON.stringify({ ...SOURCE, channels: [1, -2] }))).toBeNull();
    expect(readIdnMessage("not json")).toBeNull();
    expect(readIdnMessage(new ArrayBuffer(4))).toBeNull();
  });

  it("asks for IDN media on the socket's URL", () => {
    expect(idnSocketUrl("https://box.example:5555/api/v1/cantor/headphones")).toBe("wss://box.example:5555/api/v1/cantor/headphones?format=idn");
  });

  it("says why web audio from the start, and what plays", () => {
    expect(webOnlyReason(false, [IDN_PHONES_CAPABILITY])).toContain("browser version");
    expect(webOnlyReason(true, ["cantor"])).toContain("update it");
    expect(webOnlyReason(true, [IDN_PHONES_CAPABILITY])).toBe("");
    expect(idnLiveWhy({ state: "live", delayMs: 12.4, missing: 96 }, "this machine's IDN Node")).toBe("The desk's headphone bus as IDN media through this machine's IDN Node; heard 12 ms after the desk; 2 ms of sound came too late so far.");
  });
});

describe("the headphones after the Launcher restarts", () => {
  it("tries IDN media again only when the Node connection it fell back on was replaced", () => {
    expect(nodeRenewed(1, 2)).toBe(true);
    // The same connection: a real failure of IDN audio is not retried by itself.
    expect(nodeRenewed(1, 1)).toBe(false);
    // No Node known when it fell back (none at the start): not retried by itself.
    expect(nodeRenewed(null, 1)).toBe(false);
    expect(nodeRenewed(1, undefined)).toBe(false);
  });

  it("goes back to IDN media by itself after the Launcher's Node was replaced, not before", async () => {
    backend.generation = 1;
    const c = await liveClient();
    // The Launcher restarted: the sound stops, the headphones fall back to web audio.
    vi.advanceTimersByTime(IDN_LOST_MS + 10);
    expect(c.mode).toBe("web");
    expect(web.on).toBe(true);
    // Still the same connection: web audio stays.
    await vi.advanceTimersByTimeAsync(IDN_RECHECK_MS * 2);
    expect(c.mode).toBe("web");
    const socketsBefore = sockets.length;
    // The shell connected to the Launcher's new Node: IDN media is asked for again.
    backend.generation = 2;
    await vi.advanceTimersByTimeAsync(IDN_RECHECK_MS);
    expect(c.mode).toBe("idn");
    expect(web.on).toBe(false);
    expect(sockets.length).toBe(socketsBefore + 1);
    c.stop();
  });

  it("stays on web audio after a real IDN failure on the same connection", async () => {
    backend.generation = 1;
    const c = await liveClient();
    backend.onStatus!({ state: "failed", message: "the headphones output stopped" });
    expect(c.mode).toBe("web");
    await vi.advanceTimersByTimeAsync(IDN_RECHECK_MS * 3);
    expect(c.mode).toBe("web");
    c.stop();
  });
});
