// The System pages: the outputs' words, the GPU, network and storage lines, the
// logs (which one, its words, its download name), the events-only socket and the polling rule.

import { afterEach, describe, expect, it, vi } from "vitest";
import type { GpuDetails, LogTail, OutputReport, OutputState, ServerInfo, VolumeInfo } from "$protocol";
import type { SocketLike } from "@vesper/client";
import { AppState } from "./app.svelte";
import { SiteEvents, eventsUrl, retryDelay } from "./events";
import { EVENT_PAGES, polled } from "./nav";
import {
  bindText,
  folderText,
  framesText,
  gpuLines,
  logChoice,
  logFileName,
  logSourceText,
  logValue,
  modeText,
  outputState,
  outputsSummary,
  portText,
  shownInterfaces,
  transportText,
  volumeUse,
} from "./status";

const live = (over: Partial<OutputState> = {}): OutputState => ({
  name: "Main",
  kind: "display",
  origin: "binding",
  binding: "o1",
  width: 1920,
  height: 1080,
  frameRate: { num: 60000, den: 1001 },
  delayFrames: 0,
  status: "ok",
  detail: null,
  framesSent: 1234567,
  framesDropped: 0,
  errors: 0,
  embedAudio: false,
  audioDb: 0,
  audioMuted: false,
  ...over,
});
const out = (over: Partial<OutputReport> = {}): OutputReport => ({
  binding: "o1",
  name: "Main",
  screen: "s1",
  screenName: "Audience",
  screenEnabled: true,
  transport: "display",
  enabled: true,
  live: live(),
  ...over,
});

describe("the outputs", () => {
  it("say how each sends and whether it does", () => {
    expect(transportText("idn")).toBe("IDN Open Protocol (compatible with NDI®)");
    expect(transportText("window")).toBe("Display (window)");
    expect(transportText("something-new")).toBe("Not set up");
    expect(outputState(out())).toEqual({ tone: "ok", label: "Sending" });
    expect(outputState(out({ screenEnabled: false }))).toEqual({ tone: "ok", label: "Sending black (screen off)" });
    expect(outputState(out({ enabled: false, live: null }))).toEqual({ tone: "off", label: "Switched off" });
    expect(outputState(out({ live: null }))).toEqual({ tone: "off", label: "Not running" });
    expect(outputState(out({ live: live({ status: "unavailable", detail: "not connected" }) })).tone).toBe("error");
    expect(outputState(out({ live: live({ status: "error" }) })).tone).toBe("warn");
  });

  it("give the mode and the frame counters", () => {
    expect(modeText(out())).toBe("1920×1080 · 59.94 fps");
    expect(modeText(out({ live: live({ frameRate: { num: 30, den: 1 }, delayFrames: 2 }) }))).toBe("1920×1080 · 30 fps · delay 2 frames");
    expect(modeText(out({ live: null }))).toBe("–");
    expect(framesText(out())).toBe("1 234 567 sent");
    expect(framesText(out({ live: live({ framesSent: 10, framesDropped: 3, errors: 1 }) }))).toBe("10 sent · 3 dropped · 1 error");
    expect(framesText(out({ live: null }))).toBe("–");
  });

  it("are summed up", () => {
    expect(outputsSummary([])).toBe("No outputs set up.");
    const list = [out(), out({ live: live({ status: "unavailable" }) }), out({ enabled: false, live: null })];
    expect(outputsSummary(list)).toBe("1 of 3 sending · 1 with problems · 1 off");
  });
});

describe("the machine", () => {
  const gpu = (over: Partial<GpuDetails> = {}): GpuDetails => ({
    name: "Example GPU",
    backend: "Vulkan",
    deviceType: "DiscreteGpu",
    driver: "radv 25.0",
    software: false,
    vramTotal: 8e9,
    vramUsed: 1e9,
    videoDecoder: "VA-API",
    softwareDecode: false,
    ...over,
  });

  it("describes the GPU and video decoding", () => {
    const l = Object.fromEntries(gpuLines(gpu()).map((x) => [x.label, x.value]));
    expect(l).toEqual({ GPU: "Example GPU", Backend: "Vulkan · Discrete GPU", Driver: "radv 25.0", "Video memory": "1.0 GB used of 8.0 GB", "Video decoding": "On the GPU (VA-API)" });
    const sw = Object.fromEntries(gpuLines(gpu({ software: true, deviceType: "Cpu", vramTotal: null, vramUsed: null, videoDecoder: null })).map((x) => [x.label, x.value]));
    expect(sw.GPU).toMatch(/software rendering/);
    expect(sw.Backend).toBe("Vulkan · CPU (software)");
    expect(sw["Video memory"]).toBeUndefined();
    expect(sw["Video decoding"]).toBe("Software: no GPU decoder found");
    expect(gpuLines(gpu({ name: null }))).toEqual([{ label: "GPU", value: "The renderer isn't running yet." }]);
    expect(gpuLines(gpu({ softwareDecode: true })).at(-1)!.value).toBe("Software (asked for)");
  });

  it("names the ports and lists interfaces up first, loopback last", () => {
    expect(portText({ port: 5555, what: "api", address: "0.0.0.0" })).toMatch(/apps/);
    expect(portText({ port: 1, what: "newThing", address: "::" })).toBe("newThing");
    expect(bindText("0.0.0.0")).toBe("every interface");
    expect(bindText("127.0.0.1")).toBe("127.0.0.1");
    const i = (name: string, up: boolean, loopback = false) => ({ name, up, loopback, ipv4: [], ipv6: [], mdns: false });
    expect(shownInterfaces([i("lo", true, true), i("wlan0", false), i("eth0", true)]).map((x) => x.name)).toEqual(["eth0", "wlan0", "lo"]);
  });

  it("shows each volume's use, amber below 10 % free, red below 5 %", () => {
    const v = (available: number): VolumeInfo => ({ mount: "/", filesystem: "ext4", total: 1000e9, available, folders: [] });
    expect(volumeUse(v(500e9))).toEqual({ used: 0.5, text: "500 GB free of 1.0 TB", tone: "ok" });
    expect(volumeUse(v(80e9)).tone).toBe("warn");
    expect(volumeUse(v(40e9)).tone).toBe("error");
    expect(volumeUse({ ...v(0), total: 0 }).used).toBe(0);
    expect(folderText("mediaLibrary")).toBe("Media library");
  });
});

describe("the logs", () => {
  it("are chosen by a select's value", () => {
    for (const c of [{ kind: "server" }, { kind: "launcher" }, { kind: "node", fingerprint: "ab12" }] as const) expect(logChoice(logValue(c))).toEqual(c);
    expect(logChoice("garbage")).toEqual({ kind: "server" });
  });

  it("say where they come from, and download under a dated name", () => {
    const t = (over: Partial<LogTail>): LogTail => ({ text: "a\nb\n", truncated: false, size: 4, source: "memory", ...over });
    expect(logSourceText(t({}))).toBe("Since the server started · all of it shown");
    expect(logSourceText(t({ source: "file", path: "/x/launcher.log", size: 2e6, truncated: true }))).toBe("/x/launcher.log · 2.0 MB · the last 4 B shown");
    expect(logSourceText(t({ source: "none", note: "no log file" }))).toBe("no log file");
    const d = new Date(2026, 11, 2, 9, 5);
    expect(logFileName("server", d)).toBe("vesper-2026-12-02-0905.log");
    expect(logFileName("launcher", d)).toBe("vesper-launcher-2026-12-02-0905.log");
  });
});

/** A fake socket the test drives. */
class FakeSocket implements SocketLike {
  binaryType = "blob";
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: { code: number; reason: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  closed = false;
  constructor(readonly url: string) {}
  send() {}
  close() {
    this.closed = true;
  }
}

describe("the events socket", () => {
  afterEach(() => vi.useRealTimers());

  it("asks for events only, passes the site's and the Codex's changes on, and reconnects", () => {
    vi.useFakeTimers();
    expect(eventsUrl("ws://192.0.2.10:5555/api/v1/ws?protocolVersion=1&token=k")).toBe("ws://192.0.2.10:5555/api/v1/ws?protocolVersion=1&token=k&stream=events");
    expect([1, 2, 3, 4, 5, 9].map(retryDelay)).toEqual([1000, 2000, 4000, 8000, 15000, 15000]);
    const sockets: FakeSocket[] = [];
    const got: string[] = [];
    const ev = new SiteEvents(
      { siteChanged: (p) => got.push(`site ${p.join(",")}`), codexChanged: (p) => got.push(`codex ${p.join(",")}`), siteEvent: (e) => got.push(`event ${e.text}`), revoked: () => got.push("revoked"), live: (on) => got.push(`live ${on}`) },
      (u) => {
        const s = new FakeSocket(u);
        sockets.push(s);
        return s;
      },
    );
    ev.start("ws://192.0.2.10:5555/api/v1/ws?protocolVersion=1");
    expect(sockets[0]!.url).toContain("stream=events");
    sockets[0]!.onopen!({});
    sockets[0]!.onmessage!({ data: JSON.stringify({ type: "siteChanged", parts: ["pcs", "status"] }) });
    sockets[0]!.onmessage!({ data: JSON.stringify({ type: "codexChanged", parts: ["backups"] }) });
    sockets[0]!.onmessage!({ data: JSON.stringify({ type: "notice", level: "info", message: "x" }) });
    sockets[0]!.onmessage!({ data: "not json" });
    sockets[0]!.onmessage!({ data: JSON.stringify({ type: "siteEvent", event: { at: "2026-01-02T10:00:00Z", name: "device_joined", level: "info", text: "Lobby PC joined" } }) });
    expect(got).toEqual(["live true", "site pcs,status", "codex backups", "event Lobby PC joined"]);
    // Dropped: back after a pause.
    sockets[0]!.onclose!({ code: 1006, reason: "" });
    expect(got.at(-1)).toBe("live false");
    vi.advanceTimersByTime(999);
    expect(sockets.length).toBe(1);
    vi.advanceTimersByTime(1);
    expect(sockets.length).toBe(2);
    // Revoked: no retry.
    sockets[1]!.onclose!({ code: 4003, reason: "revoked" });
    vi.advanceTimersByTime(60_000);
    expect(sockets.length).toBe(2);
    expect(got.at(-1)).toBe("revoked");
    // Stopped: closed, no retry.
    ev.start("ws://192.0.2.10:5555/api/v1/ws?protocolVersion=1");
    ev.stop();
    expect(sockets[2]!.closed).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(sockets.length).toBe(3);
  });

  it("stops the polling of the pages its events keep current", () => {
    for (const p of EVENT_PAGES) {
      expect(polled(p, true)).toBe(false);
      expect(polled(p, false)).toBe(true);
    }
    for (const p of ["overview", "devices", "outputs", "hardware", "machine", "logs", "updates"] as const) expect(polled(p, true)).toBe(true);
  });
});

describe("the System pages' reads", () => {
  const ORIGIN = "http://192.0.2.10:5555";
  const SERVER: ServerInfo = { id: "srv-1", name: "Booth A", version: "0.5.0", protocolVersion: 1, capabilities: ["site"], auth: "local", siteId: "00112233aabbccdd" };
  let app: AppState | null = null;
  afterEach(() => {
    app?.stop();
    app = null;
    vi.unstubAllGlobals();
  });

  it("read the outputs, the machine and the logs, and say why not", async () => {
    const asked: string[] = [];
    let launcherDown = false;
    const json = (status: number, v: unknown) => new Response(JSON.stringify(v), { status });
    vi.stubGlobal("fetch", (url: string) => {
      const u = new URL(url);
      const path = u.pathname.replace(/^\/api\/v1/, "");
      asked.push(`${path}${u.search}`);
      if (path === "/server") return Promise.resolve(json(200, SERVER));
      if (path === "/site")
        return Promise.resolve(
          json(200, {
            name: "Grace Site",
            nameSet: true,
            enabled: true,
            running: true,
            joinMode: "code_or_approval",
            pairingOpen: false,
            you: { access: "open", signedIn: false, unlocked: false, role: "admin" },
            revision: "r1",
            membership: { state: "none" },
            idnNode: { mode: "hosted" },
            setup: { setUp: true, youHold: false },
          }),
        );
      if (path === "/outputs/status") return Promise.resolve(json(200, [out()]));
      if (path === "/server/machine") return Promise.resolve(json(403, { error: { code: "forbidden", message: "admins only" } }));
      if (path === "/server/log") return Promise.resolve(json(200, { text: "server line\n", truncated: false, size: 12, source: "memory" }));
      if (path === "/server-machine/log")
        return Promise.resolve(launcherDown ? json(503, { error: { code: "unavailable", message: "the Launcher doesn't answer" } }) : json(200, { text: "launcher line\n", truncated: false, size: 14, source: "file" }));
      return Promise.resolve(json(200, []));
    });
    const sockets: FakeSocket[] = [];
    app = new AppState(ORIGIN, 60_000, (u) => {
      const s = new FakeSocket(u);
      sockets.push(s);
      return s;
    });
    await app.boot("#/outputs");
    expect(sockets[0]?.url).toBe("ws://192.0.2.10:5555/api/v1/ws?protocolVersion=1&stream=events");
    await app.refresh();
    expect(app.outputs?.[0]?.name).toBe("Main");
    await app.loadMachineDetails();
    expect(app.machineDetails).toBeNull();
    expect(app.machineProblem).toBe("admins only");
    // Logs: this server's, then the Launcher's, then the Launcher down.
    app.go("logs");
    await vi.waitFor(() => expect(app?.log?.text).toBe("server line\n"));
    expect(asked).toContain(`/server/log?maxBytes=${256 * 1024}`);
    app.chooseLog({ kind: "launcher" });
    await vi.waitFor(() => expect(app?.log?.text).toBe("launcher line\n"));
    launcherDown = true;
    await app.loadLog();
    expect(app.logProblem).toBe("the Launcher doesn't answer");
    // With the events socket open, the site pages aren't polled; the status pages are.
    sockets[0]!.onopen!({});
    expect(app.eventsLive).toBe(true);
    app.go("pcs");
    await vi.waitFor(() => expect(asked.some((a) => a.startsWith("/site/pcs"))).toBe(true));
    const n = asked.length;
    await app.refresh(true);
    expect(asked.length).toBe(n);
  });
});
