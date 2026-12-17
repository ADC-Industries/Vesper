import { describe, expect, it } from "vitest";
import type { SlideAction } from "$protocol";
import type { MenuItem } from "../shell/menu";
import {
  actionMenu,
  actionSummary,
  addActionOp,
  addressFor,
  addressProblem,
  formatIpv6,
  isIpv6,
  socketHost,
  captureLabel,
  flattenMenu,
  makeAction,
  moveActionOp,
  moveActionTo,
  NO_CHOICES,
  removeActionOp,
  searchPalette,
  setActionOp,
  shownHttp,
  type ActionChoices,
  delayLabel,
  MAX_DELAY,
  withDelay,
} from "./actions";

const a = (id: string, kind: SlideAction["kind"]): SlideAction => ({ id, kind });
const list = [a("1", { type: "timer", timer: { id: "t" } }), a("2", { type: "prop", prop: { id: "p" }, show: false }), a("3", { type: "look", look: { id: "l", name: "Old" } })];

describe("action summaries", () => {
  it("names targets and operations", () => {
    const names = { timers: new Map([["t", "Countdown"]]), props: new Map([["p", "Logo"]]) };
    expect(actionSummary(list[0]!, names)).toBe("Start: Countdown");
    expect(actionSummary(list[1]!, names)).toBe("Hide: Logo");
    expect(actionSummary(list[2]!, names)).toBe("Old (missing)");
    expect(actionSummary(a("x", { type: "timer", timer: { id: "t" }, operation: { type: "set", seconds: 90 } }), names)).toBe("Set to 1:30: Countdown");
    expect(actionSummary(a("x", { type: "clearLayer", targets: [{ layer: "props" }, {}] }))).toBe("Props, All");
    expect(actionSummary(a("x", { type: "unsupported", sourceType: "ACTION_TYPE_X" }))).toBe("ACTION_TYPE_X (not supported)");
  });
});

describe("action ops", () => {
  it("adds at the end, removes and sets", () => {
    const n = makeAction("n", { type: "timer", timer: { id: "t", name: "T" }, operation: { type: "start" } });
    expect(addActionOp("s", list, n)).toEqual({ type: "addSlideAction", slide: "s", action: n, after: "3" });
    expect(addActionOp("s", [], n)).toEqual({ type: "addSlideAction", slide: "s", action: n });
    expect(removeActionOp("s", "2")).toEqual({ type: "removeSlideAction", slide: "s", action: "2" });
    expect(setActionOp("s", n)).toEqual({ type: "setSlideAction", slide: "s", action: n });
  });
  it("moves up and down", () => {
    expect(moveActionOp("s", list, 1, -1)).toEqual({ type: "moveSlideAction", slide: "s", action: "2" });
    expect(moveActionOp("s", list, 0, 1)).toEqual({ type: "moveSlideAction", slide: "s", action: "1", after: "2" });
    expect(moveActionOp("s", list, 2, 1)).toBeNull();
    expect(moveActionTo("s", list, 0, 2)).toEqual({ type: "moveSlideAction", slide: "s", action: "1", after: "3" });
    expect(moveActionTo("s", list, 1, 1)).toBeNull();
  });
});

describe("the new kinds' summaries", () => {
  it("names destinations, playlists, messages to devices and capture", () => {
    expect(actionSummary(a("x", { type: "slideDestination" }))).toBe("Audience and stage");
    expect(actionSummary(a("x", { type: "slideDestination", target: "stageOnly" }))).toBe("Stage only");
    expect(actionSummary(a("x", { type: "mediaPlaylist", bin: { id: "b" } }), { mediaBins: new Map([["b", "Loops"]]) })).toBe("Loops (first item)");
    expect(actionSummary(a("x", { type: "audioPlaylist", playlist: { id: "p", name: "Pre-service" }, item: "i" }))).toBe("Pre-service");
    expect(actionSummary(a("x", { type: "communication", protocol: "udp", address: "10.0.0.5:9000", message: "go" }))).toBe("UDP 10.0.0.5:9000");
    expect(actionSummary(a("x", { type: "communication", protocol: "http", method: "POST", address: "", message: "" }))).toBe("POST no address");
    expect(actionSummary(a("x", { type: "capture", operation: { type: "startRecording" } }))).toBe("Start recording");
    expect(captureLabel({ type: "startStream", target: "t1" }, new Map([["t1", "Main stream"]]))).toBe("Start streaming: Main stream");
    expect(captureLabel({ type: "stopStream" })).toBe("Stop streaming: every target");
  });
  it("shows an HTTP address as scheme://host:port only (review 4)", () => {
    const http = (address: string) => actionSummary(a("x", { type: "communication", protocol: "http", method: "GET", address, message: "" }));
    expect(http("http://admin:Secret1@lights.local/api?token=abc")).toBe("GET http://lights.local");
    expect(http("HTTPS://u:p@[2001:db8::1]:8443/x")).toBe("GET https://[2001:db8::1]:8443");
    expect(http("http://cam.local/cgi?login=admin@site.example&pwd=Secret1")).toBe("GET http://cam.local");
    expect(http("http://")).toBe("GET http://");
    for (const odd of ["http://u:pa/ss@192.0.2.9/x", "http://example.org\\@127.0.0.1/"]) {
      expect(shownHttp(odd)).toBe("http://(address not shown)");
      expect(addressProblem("http", odd)).toMatch(/% escapes/);
    }
    expect(http("http://example.org:8080/a")).not.toMatch(/Secret|token|\/a/);
  });

  // Review 5: ports read as the server reads them: 0–65535, an empty one (`host:`) is none.
  it("reads ports as the server does", () => {
    expect(addressProblem("http", "http://cam.local:70000/x")).toMatch(/0 to 65535/);
    expect(addressProblem("http", "https://example.org:http/x")).toMatch(/0 to 65535/);
    expect(shownHttp("http://cam.local:70000/x")).toBe("http://(address not shown)");
    expect(addressProblem("http", "http://cam.local:/x")).toBeNull();
    expect(shownHttp("http://cam.local:/x")).toBe("http://cam.local");
    expect(addressProblem("http", "http://cam.local:65535/x")).toBeNull();
    expect(shownHttp("http://u:p@[2001:db8::1]:0/x")).toBe("http://[2001:db8::1]:0");
    expect(addressProblem("http", "http://u:p/w@192.0.2.9/x")).toMatch(/% escapes/);
  });

  it("checks device addresses", () => {
    expect(addressProblem("tcp", "")).toBe("Enter the device's address");
    expect(addressProblem("tcp", "10.0.0.5:9000")).toBeNull();
    expect(addressProblem("udp", "[::1]:7000")).toBeNull();
    expect(addressProblem("udp", "10.0.0.5")).toMatch(/host:port/);
    expect(addressProblem("tcp", "host:70000")).toMatch(/0 to 65535/);
    expect(addressProblem("http", "http://10.0.0.5/api")).toBeNull();
    expect(addressProblem("http", "10.0.0.5/api")).toMatch(/http/);
  });
});

// Review 6: TCP / UDP addresses read as the server reads them (communication::socket_host).
describe("TCP and UDP addresses", () => {
  it("are read as the server reads them, with its messages", () => {
    for (const ok of ["cam.local:0", "192.0.2.10:9000", "[2001:db8::1]:9000", "2001:db8::1:80", "::1%lo:9000", "cam.local:+80"]) {
      expect(addressProblem("tcp", ok), ok).toBeNull();
    }
    expect(addressProblem("tcp", "cam@x:9000")).toBe("A TCP or UDP address is host:port (an IPv6 one [address]:port)");
    for (const bad of ["cam?x:1", "cam#x:1", "cam\\x:1", "[cam.local]:80", "a b:1", "10.0.0.5"]) {
      expect(addressProblem("udp", bad), bad).toMatch(/host:port \(an IPv6 one/);
    }
    expect(addressProblem("tcp", ":9000")).toBe("The address has no host");
    expect(addressProblem("tcp", "cam.local:")).toBe("The port is a number from 0 to 65535");
    expect(addressProblem("tcp", "http://cam.local/go")).toBe("A TCP or UDP address is host:port, not a URL");
    expect(addressProblem("tcp", "http://")).toBe("Enter the device's address");
    expect(socketHost("2001:db8::1:80")).toEqual({ host: "2001:db8::1", port: 80 });
  });

  it("are summarized as host:port as read, never showing one that can't be read", () => {
    const sum = (protocol: "tcp" | "udp", address: string) => actionSummary(a("x", { type: "communication", protocol, address, message: "go" }));
    expect(sum("tcp", " cam.local:9000 ")).toBe("TCP cam.local:9000");
    expect(sum("udp", "2001:db8::1:80")).toBe("UDP [2001:db8::1]:80");
    expect(sum("tcp", "[2001:db8::1]:9000")).toBe("TCP [2001:db8::1]:9000");
    expect(sum("tcp", "cam.local:+80")).toBe("TCP cam.local:80");
    for (const bad of ["http://admin:pw@cam.local:8080/cue", "admin:secret@cam:1", "a b:1", "10.0.0.5", "cam.local:99999", ":9000"]) {
      expect(sum("tcp", bad), bad).toBe("TCP (address not shown)");
    }
    expect(sum("udp", "")).toBe("UDP no address");
    expect(sum("udp", "  ")).toBe("UDP no address");
    expect(sum("tcp", "http://")).toBe("TCP no address");
  });

  it("are converted or cleared when the protocol changes", () => {
    expect(addressFor("http://", "http", "tcp")).toBe("");
    expect(addressFor("http://admin:pw@cam.local:8080/cue?x=1", "http", "udp")).toBe("cam.local:8080");
    expect(addressFor("https://[2001:db8::1]:9000/x", "http", "tcp")).toBe("[2001:db8::1]:9000");
    expect(addressFor("http://cam.local/cue", "http", "tcp")).toBe("");
    expect(addressFor("192.0.2.10:9000", "tcp", "udp")).toBe("192.0.2.10:9000");
    expect(addressFor("192.0.2.10:9000", "udp", "http")).toBe("http://192.0.2.10:9000");
    expect(addressFor("2001:db8::1:80", "tcp", "http")).toBe("http://[2001:db8::1]:80");
    expect(addressFor("", "tcp", "http")).toBe("http://");
    expect(addressFor("not an address", "tcp", "http")).toBe("http://");
    for (const p of ["tcp", "udp"] as const) {
      for (const from of ["http://", "http://admin:pw@cam.local:8080/cue", "http://cam.local/cue"]) {
        expect(addressProblem(p, addressFor(from, "http", p)) ?? "", from).not.toMatch(/host:port|URL|port is/);
      }
    }
  });
});

// Review 7: bracketed addresses as Rust's SocketAddr reads them; a ':' in a host is IPv6 only;
// a newer version's protocol's URL is read as a URL.
describe("TCP and UDP addresses (review 7)", () => {
  it("read a bracketed host as a real IPv6 address with a port of digits only", () => {
    for (const bad of ["[1:2]:80", "[:::]:80", "[::1]:+80", "[::1%lo]:80", "[1::2::3]:80", "[::1]:70000", "[1.2.3.4]:80"]) {
      expect(addressProblem("tcp", bad), bad).toMatch(/host:port|0 to 65535/);
    }
    for (const ok of ["[::1]:80", "[2001:db8::1%2]:9000", "[::ffff:192.0.2.1]:7", "[1:2:3:4:5:6:7:8]:1", "[0:0:0:0:0:0:192.0.2.1]:5"]) {
      expect(addressProblem("udp", ok), ok).toBeNull();
    }
    expect(socketHost("[2001:db8::1%2]:9000")).toEqual({ host: "2001:db8::1", port: 9000 });
    expect(isIpv6("1:2:3:4:5:6:7:8:9")).toBe(false);
    expect(isIpv6("1:2:3:4:5:6:7::")).toBe(true);
    expect(isIpv6("1:2:3:4:5:6:7:8::")).toBe(false);
    expect(isIpv6("::01.2.3.4")).toBe(false);
  });

  it("refuse a host holding ':' that isn't an IPv6 address, never showing it", () => {
    const sum = (address: string) => actionSummary(a("x", { type: "communication", protocol: "tcp", address, message: "go" }));
    for (const bad of ["admin:secret:9000", "a:b:c:80", "cam.local:x:80"]) {
      expect(addressProblem("tcp", bad), bad).toMatch(/host:port \(an IPv6 one/);
      expect(sum(bad), bad).toBe("TCP (address not shown)");
    }
    for (const ok of ["fe80::1%eth0:9000", "2001:db8::1%2:80"]) expect(addressProblem("tcp", ok), ok).toBeNull();
  });

  it("read a newer version's protocol's address holding :// as a URL", () => {
    const sum = (address: string) => actionSummary(a("x", { type: "communication", protocol: "unknown", address, message: "go" }));
    expect(sum("ws://admin:pw@cam.local:81/cue")).toMatch(/ ws:\/\/cam\.local:81$/);
    expect(sum("cam.local:9000")).toMatch(/ cam\.local:9000$/);
    expect(addressProblem("unknown", "ws://cam.local/cue")).toBeNull();
    expect(addressFor("ws://admin:pw@cam.local:81/cue", "unknown", "tcp")).toBe("cam.local:81");
    expect(addressFor("ws://cam.local/cue", "unknown", "udp")).toBe("");
    expect(addressFor("cam.local:9000", "unknown", "tcp")).toBe("cam.local:9000");
    expect(addressFor("cam.local:9000", "unknown", "http")).toBe("http://cam.local:9000");
  });
});

// Review 8: an IPv6 host shown as the server shows it (Rust's Ipv6Addr display, checked
// against rustc's output); HTTP addresses of another scheme refused and rebuilt.
describe("addresses (review 8)", () => {
  it("show an IPv6 address as Rust writes it", () => {
    for (const [typed, rust] of [
      ["0:0:0:0:0:0:192.0.2.1", "::c000:201"],
      ["2001:DB8::1", "2001:db8::1"],
      ["::ffff:192.0.2.1", "::ffff:192.0.2.1"],
      ["0:0:0:0:0:FFFF:C000:0201", "::ffff:192.0.2.1"],
      ["2001:db8:0:0:1:0:0:1", "2001:db8::1:0:0:1"],
      ["2001:0:0:1:0:0:0:1", "2001:0:0:1::1"],
      ["2001:db8:0:1:1:1:1:1", "2001:db8:0:1:1:1:1:1"],
      ["0:0:0:0:0:0:0:0", "::"],
      ["0:0:0:0:0:0:0:1", "::1"],
      ["1:0:0:0:0:0:0:0", "1::"],
      ["0:0:1::", "0:0:1::"],
      ["::0:1:2:3:4:5:6", "::1:2:3:4:5:6"],
      ["0001:0db8::00ff", "1:db8::ff"],
      ["1:2:3:4:5:6:7:8", "1:2:3:4:5:6:7:8"],
    ]) {
      expect(formatIpv6(typed!), typed).toBe(rust);
    }
    const sum = (address: string) => actionSummary(a("x", { type: "communication", protocol: "tcp", address, message: "go" }));
    expect(sum("[0:0:0:0:0:0:192.0.2.1]:5")).toBe("TCP [::c000:201]:5");
    expect(sum("[2001:DB8::1]:80")).toBe("TCP [2001:db8::1]:80");
    expect(sum("[fe80::1%2]:80")).toBe("TCP [fe80::1]:80");
  });

  it("refuse an HTTP address of another scheme, and rebuild it when switching to HTTP", () => {
    expect(addressProblem("http", "ws://cam.local/cue")).toBe("An http:// or https:// address");
    expect(addressProblem("http", "ws://")).toBe("An http:// or https:// address");
    expect(addressProblem("http", "cam.local/cue")).toBe("An http:// or https:// address");
    expect(addressProblem("http", "http://")).toBe("Enter the device's address");
    expect(addressProblem("http", "")).toBe("Enter the device's address");
    expect(addressFor("ws://admin:pw@cam.local:81/cue", "unknown", "http")).toBe("http://cam.local:81");
    expect(addressFor("ws://[2001:db8::1]/x", "unknown", "http")).toBe("http://[2001:db8::1]");
    expect(addressFor("ws://", "unknown", "http")).toBe("http://");
    expect(addressFor("ws://u:p/w@cam.local/x", "unknown", "http")).toBe("http://");
    expect(addressFor("HTTPS://cam.local/x", "unknown", "http")).toBe("HTTPS://cam.local/x");
    expect(addressFor("ws://cam.local/cue", "unknown", "unknown")).toBe("ws://cam.local/cue");
    expect(addressProblem("http", addressFor("ws://admin:pw@cam.local:81/cue", "unknown", "http"))).toBeNull();
  });
});

describe("the Add Action menu", () => {
  const c: ActionChoices = {
    ...NO_CHOICES,
    timers: [{ id: "t", name: "Countdown" }],
    looks: [{ id: "l", name: "Worship" }],
    macros: [
      { id: "m1", name: "Walk-in" },
      { id: "m2", name: "Service start" },
    ],
    streamTargets: [{ id: "s", name: "Main stream" }],
    audioInputs: [{ id: "ai", name: "Pulpit" }],
  };
  const labels = (items: MenuItem[]) => items.flatMap((i) => (i.type === "item" ? [i.label] : []));
  const find = (items: MenuItem[], label: string) => items.find((i) => i.type === "item" && i.label === label) as Extract<MenuItem, { type: "item" }>;

  it("lists the kinds in order, greying those with nothing to act on", () => {
    const m = actionMenu(c, () => {});
    expect(labels(m)).toEqual(["Clear", "Audience Look", "Stage Theme", "Slide Destination", "Timer", "Props", "Message", "Media Playlist", "Audio Playlist", "Communication", "Audio Input", "Video Input", "Macro", "Capture", "Start Track"]);
    expect(find(m, "Props").disabled).toBe(true);
    expect(find(m, "Props").title).toBe("There are no props");
    expect(labels(find(find(m, "Audio Input").submenu!, "Pulpit").submenu!)).toEqual(["On", "Off", "Set level…"]);
    expect(find(actionMenu(NO_CHOICES, () => {}), "Audio Input")).toMatchObject({ disabled: true, title: expect.stringMatching(/no audio inputs/) });
    expect(find(m, "Timer").disabled).toBeUndefined();
  });
  it("adds the picked kind, leaving the edited macro out", () => {
    const got: unknown[] = [];
    const m = actionMenu(c, (k) => got.push(k), "m1");
    expect(labels(find(m, "Macro").submenu!)).toEqual(["Service start"]);
    find(find(find(m, "Timer").submenu!, "Countdown").submenu!, "Reset").run!();
    find(find(m, "Slide Destination").submenu!, "Stage only").run!();
    expect(got).toEqual([
      { type: "timer", timer: { id: "t", name: "Countdown" }, operation: { type: "reset" } },
      { type: "slideDestination", target: "stageOnly" },
    ]);
    expect(labels(find(find(m, "Capture").submenu!, "Start streaming").submenu!)).toEqual(["Every target", "Main stream"]);
  });
  it("starts a Cantor Live backing track, greyed when the desk has none", () => {
    expect(find(actionMenu(NO_CHOICES, () => {}), "Start Track")).toMatchObject({ disabled: true, title: expect.stringMatching(/no backing tracks/) });
    const got: unknown[] = [];
    const m = actionMenu({ ...c, cantorTracks: [{ id: "song-a", name: "Song A" }] }, (k) => got.push(k));
    find(find(m, "Start Track").submenu!, "Song A").run!();
    expect(got).toEqual([{ type: "cantorTrack", track: "song-a" }]);
    const names = { cantorTracks: new Map([["song-a", "Song A"]]) };
    expect(actionSummary(a("x", { type: "cantorTrack", track: "song-a" }), names)).toBe("Song A");
    expect(actionSummary(a("x", { type: "cantorTrack", track: "song-a", countIn: false }), names)).toBe("Song A (no count-in)");
    expect(actionSummary(a("x", { type: "cantorTrack", track: "gone" }), names)).toBe("gone (missing)");
    expect(actionSummary(a("x", { type: "cantorTrack" }), names)).toBe("No track");
  });
  it("flattens into the Action Palette and searches it", () => {
    const got: unknown[] = [];
    const p = flattenMenu(actionMenu(c, (k) => got.push(k)));
    expect(p.map((e) => e.label)).toContain("Timer ▸ Countdown ▸ Start");
    const hits = searchPalette(p, "count stop");
    expect(hits.map((e) => e.label)).toEqual(["Timer ▸ Countdown ▸ Stop"]);
    hits[0]!.run!();
    expect(got).toEqual([{ type: "timer", timer: { id: "t", name: "Countdown" }, operation: { type: "stop" } }]);
    // Greyed kinds stay findable (with why), after the enabled ones.
    const props = searchPalette(p, "props");
    expect(props[props.length - 1]).toMatchObject({ label: "Props", disabled: true });
    const mic = searchPalette(p, "pulpit off");
    mic[0]!.run!();
    expect(got.at(-1)).toEqual({ type: "audioInput", input: { id: "ai", name: "Pulpit" }, on: false });
  });
});

describe("action delays", () => {
  const look = a("d", { type: "look", look: { id: "l" } });
  it("sets, clamps and clears the delay", () => {
    expect(withDelay(look, 1.5)).toEqual({ ...look, delay: 1.5 });
    expect(withDelay(look, 0.0004)).toEqual(look);
    expect(withDelay(look, 2.34567)).toEqual({ ...look, delay: 2.346 });
    expect(withDelay(look, 9999)).toEqual({ ...look, delay: MAX_DELAY });
    expect(withDelay(look, -3)).toEqual(look);
    expect(withDelay(look, Number.NaN)).toEqual(look);
    // 0 leaves the field out (the server's default), keeping the rest.
    const off = withDelay({ ...look, delay: 4, enabled: false }, 0);
    expect(off).toEqual({ ...look, enabled: false });
    expect("delay" in off).toBe(false);
    // The action it came from is left as it was.
    const had = { ...look, delay: 4 };
    withDelay(had, 0);
    expect(had.delay).toBe(4);
  });
  it("labels the badge", () => {
    expect(delayLabel(undefined)).toBeNull();
    expect(delayLabel(0)).toBeNull();
    expect(delayLabel(-1)).toBeNull();
    expect(delayLabel(0.5)).toBe("0.5 s");
    expect(delayLabel(12)).toBe("12 s");
    expect(delayLabel(59.999)).toBe("1:00");
    expect(delayLabel(90)).toBe("1:30");
    expect(delayLabel(125.5)).toBe("2:05.5");
    expect(delayLabel(3600)).toBe("60:00");
  });
});

describe("audio input actions", () => {
  const input = { id: "ai", name: "Old name" };
  const names = { audioInputs: new Map([["ai", "Pulpit"]]) };
  it("summarize what they do", () => {
    expect(actionSummary({ id: "1", kind: { type: "audioInput", input, on: true } }, names)).toBe("On: Pulpit");
    expect(actionSummary({ id: "2", kind: { type: "audioInput", input, on: true, levelDb: -6 } }, names)).toBe("On at −6 dB: Pulpit");
    expect(actionSummary({ id: "3", kind: { type: "audioInput", input, levelDb: -12.5 } }, names)).toBe("Level −12.5 dB: Pulpit");
    expect(actionSummary({ id: "4", kind: { type: "audioInput", input, on: false } }, {})).toBe("Off: Old name");
    expect(actionSummary({ id: "5", kind: { type: "audioInput", input: { id: "gone" } } }, names)).toBe("Nothing: (missing)");
  });
});
