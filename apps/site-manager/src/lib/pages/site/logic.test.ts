import { describe, expect, it } from "vitest";
import type { ImportCollection } from "$protocol";
import {
  apiWarning,
  siteNameProblem,
  canRestartService,
  connectionText,
  idnCompatBadge,
  damagedWarning,
  defaultChoices,
  deviceKindLine,
  deviceSummary,
  healthText,
  eventLine,
  eventText,
  importNote,
  isVesperBox,
  relayToggle,
  importOptions,
  importRequest,
  inOtherSite,
  isJoinEvent,
  isThisBox,
  membershipText,
  mmss,
  passphraseProblem,
  serviceState,
  spacedCode,
  withSiteEvent,
  kbpsText,
  linkLine,
  needText,
  slowText,
  testLine,
} from "./logic";
import type { SiteEvent } from "$protocol";

const col = (id: string, comparison: ImportCollection["comparison"], extra: Partial<ImportCollection> = {}): ImportCollection => ({
  collection: { id, name: id, documents: 3, seq: 1 },
  comparison,
  active: false,
  tooNew: false,
  ...extra,
});

describe("devices", () => {
  it("summarises the site, leaving removed machines out", () => {
    expect(deviceSummary([{ health: "online" }, { health: "needsAttention" }, { health: "offline" }, { health: "removed" }])).toBe(
      "3 devices · 2 online · 1 needs attention",
    );
    expect(deviceSummary([{ health: "online" }])).toBe("1 device · 1 online");
    // The server's own services are no machines.
    expect(deviceSummary([{ health: "online" }, { health: "online", builtIn: true }, { health: "online", builtIn: true }])).toBe("1 device · 1 online");
  });
  it("says what a device is, and that it relays pairings", () => {
    const d = { kind: "app", node: false };
    expect(deviceKindLine(d)).toBe("App");
    expect(deviceKindLine({ ...d, node: true, relay: true })).toBe("App · IDN Node · Relays pairings");
    expect(deviceKindLine({ ...d, kind: "output" })).toBe("Output");
  });
  it("offers the relay toggle only for a Vesper box, or to take a mark off (M-6)", () => {
    const d = { kind: "app", name: "LOBBY (Vesper)", health: "online" as const };
    expect(isVesperBox(d)).toBe(true);
    expect(relayToggle(d)).toBe(true);
    // Another program's app, a display box or camera PC named like one, only the suffix.
    expect(relayToggle({ ...d, name: "Lighting desk" })).toBe(false);
    expect(relayToggle({ ...d, kind: "output" })).toBe(false);
    expect(relayToggle({ ...d, kind: "input" })).toBe(false);
    expect(isVesperBox({ kind: "app", name: " (Vesper)" })).toBe(false);
    expect(isVesperBox({ kind: "app", name: "BOX (Vesper) spare" })).toBe(false);
    // A machine marked anyway can have its mark taken off.
    expect(relayToggle({ ...d, kind: "output", relay: true })).toBe(true);
    // Never the Codex's own membership or a removed machine.
    expect(relayToggle({ ...d, builtIn: true })).toBe(false);
    expect(relayToggle({ ...d, health: "removed" })).toBe(false);
  });
  it("puts the reason after the health", () => {
    expect(healthText({ health: "needsAttention", reason: "Too warm" })).toBe("Needs attention: Too warm");
    expect(healthText({ health: "online" })).toBe("Online");
  });
  it("says how a machine is connected (IDN's machine list)", () => {
    expect(connectionText({ connections: ["lan"] })).toBe("Connected on the LAN");
    expect(connectionText({ connections: ["link"] })).toBe("Connected over IDN's link");
    expect(connectionText({ connections: ["lan", "link"] })).toBe("Connected on the LAN and over IDN's link");
    expect(connectionText({ connections: [] })).toBeNull();
    expect(connectionText({})).toBeNull();
  });
  it("badges an IDN that doesn't work with the site, nothing otherwise", () => {
    expect(idnCompatBadge({ idnCompat: "tooOld" })?.label).toBe("IDN too old");
    expect(idnCompatBadge({ idnCompat: "tooNew" })?.title).toContain("update Vesper on the site's server");
    expect(idnCompatBadge({ idnCompat: "ok" })).toBeNull();
    expect(idnCompatBadge({ idnCompat: "unknown" })).toBeNull();
    expect(idnCompatBadge({})).toBeNull();
  });
  it("names a service's state, an unknown one as it is", () => {
    expect(serviceState("running")).toEqual({ label: "Running", status: "ok" });
    expect(serviceState("failed").status).toBe("error");
    expect(serviceState("no_session").label).toBe("Waiting for a log-in");
    expect(serviceState("sleeping")).toEqual({ label: "sleeping", status: "off" });
    expect(serviceState("").label).toBe("Unknown");
  });
  it("offers Restart unless the service isn't there or restarts already", () => {
    expect(canRestartService({ id: "display", state: "running" })).toBe(true);
    expect(canRestartService({ id: "display", state: "failed" })).toBe(true);
    expect(canRestartService({ id: "display", state: "unsupported" })).toBe(false);
    expect(canRestartService({ id: "display", state: "restarting" })).toBe(false);
    expect(canRestartService({ id: "display", state: "running" }, ["display"])).toBe(false);
  });
});

describe("codes", () => {
  it("spaces six digits and counts down", () => {
    expect(spacedCode("482913")).toBe("482 913");
    expect(spacedCode(" 482 913 ")).toBe("482 913");
    // A Launcher request's check code, as the server gives it.
    expect(spacedCode("305718")).toBe("305 718");
    expect(mmss(581)).toBe("9:41");
    expect(mmss(-3)).toBe("0:00");
  });
  it("lists join, device and pairing events under Recently", () => {
    expect(isJoinEvent({ name: "join_requested" })).toBe(true);
    expect(isJoinEvent({ name: "key_requested" })).toBe(true);
    expect(isJoinEvent({ name: "device_offline" })).toBe(true);
    expect(isJoinEvent({ name: "two_sites" })).toBe(false);
  });
});

describe("export form", () => {
  it("needs 8 characters, typed twice the same", () => {
    expect(passphraseProblem("short", "short")).toMatch(/8 characters/);
    expect(passphraseProblem("long enough", "long enougj")).toMatch(/don't match/);
    expect(passphraseProblem("long enough", "long enough")).toBeNull();
    expect(passphraseProblem("long enough")).toBeNull();
  });
});

describe("import choices", () => {
  const preview = {
    collections: [
      col("new", "new"),
      col("same", "same"),
      col("newer", "newer"),
      col("active", "older", { active: true }),
      col("trash", "inTrash"),
      col("future", "new", { tooNew: true }),
    ],
  };
  it("offers what the server can do with each", () => {
    expect(importOptions(preview.collections[0]!)).toEqual(["add", "skip"]);
    expect(importOptions(preview.collections[2]!)).toEqual(["keep", "replace"]);
    expect(importOptions(preview.collections[3]!)).toEqual(["keep"]);
    expect(importOptions(preview.collections[4]!)).toEqual(["skip"]);
    expect(importOptions(preview.collections[5]!)).toEqual(["skip"]);
    expect(importNote(preview.collections[3]!)).toMatch(/show another/);
    expect(importNote(preview.collections[0]!)).toBeNull();
  });
  it("defaults to the server's defaults: add new ones, keep the rest", () => {
    expect(defaultChoices(preview)).toEqual({ new: "add", same: "keep", newer: "keep", active: "keep", trash: "skip", future: "skip" });
    expect(importRequest("pass phrase", preview, defaultChoices(preview), { backups: true, site: false })).toEqual({ passphrase: "pass phrase", skip: ["future"] });
  });
  it("sends replace and skip for the operator's choices, never replacing the shown one", () => {
    const req = importRequest("pass phrase", preview, { new: "skip", newer: "replace", active: "replace" }, { backups: false, site: true });
    expect(req).toEqual({ passphrase: "pass phrase", replace: ["newer"], skip: ["new", "future"], backups: false, site: true });
  });
});

describe("membership", () => {
  it("says where this server stands", () => {
    expect(membershipText({ state: "none", connected: false })).toMatch(/its own site/);
    expect(membershipText({ state: "enrolled", server: "hall.example", connected: true })).toBe("In the site at hall.example · connected");
    expect(membershipText({ state: "wrongCode", triesLeft: 2, connected: false })).toBe("Wrong code. 2 tries left.");
    expect(inOtherSite({ state: "waitingForApproval", connected: false })).toBe(true);
    expect(inOtherSite({ state: "none", connected: false })).toBe(false);
  });
});

describe("backups", () => {
  it("says which set is this box's, also when the list came from the Codex box", () => {
    const codexBox = { thisBox: true, set: { machine: "codex-box" } };
    const showBox = { thisBox: false, set: { machine: "show-box" } };
    expect(isThisBox(codexBox, "codex-box", false)).toBe(true);
    expect(isThisBox(showBox, "codex-box", false)).toBe(false);
    // Oriel on the show box, the list read from the Codex box through the side connection.
    expect(isThisBox(codexBox, "show-box", true)).toBe(false);
    expect(isThisBox(showBox, "show-box", true)).toBe(true);
    expect(isThisBox(showBox, "", true)).toBe(false);
  });
});

describe("Recently", () => {
  const ev = (text: string, at = "2026-11-23T10:41:00Z"): SiteEvent => ({ name: "device_joined", level: "ok", text, at, detail: {} });

  it("puts a live siteEvent first and keeps at most the limit", () => {
    const list = [ev("b", "2026-11-23T10:40:00Z"), ev("a", "2026-11-23T10:39:00Z")];
    expect(withSiteEvent(list, ev("c")).map((e) => e.text)).toEqual(["c", "b", "a"]);
    expect(withSiteEvent(list, ev("c"), 2).map((e) => e.text)).toEqual(["c", "b"]);
  });

  it("says how often the sound desk was late, by the desk's own figures", () => {
    // The details as the site's log gave them.
    const start = { now: true, count: 30, last_ms: 18.855, repeats: 13, threshold_ms: 5, worst_ms: 20.229 };
    const end = { now: false, count: 30, times: 2, episode_worst_ms: 18.855, lasted_ms: 1001.09, repeats: 13 };
    const line = (detail: object) => eventText({ name: "behind", text: "IDN's words", detail });
    expect(line(start)).toBe("the sound desk started running late, by 18.9 ms; 30 times since it started");
    expect(line(end)).toBe("the sound desk is on time again: it was late 2 times, up to 18.9 ms; 30 times since it started");
    expect(line({ ...start, count: 1 })).toBe("the sound desk started running late, by 18.9 ms");
    expect(line({ ...end, count: 1, times: 1 })).toBe("the sound desk is on time again: it was late once, up to 18.9 ms");
    // Without the figures: the words as they came.
    expect(line({})).toBe("IDN's words");
  });

  it("says how many of the same event the log held back before a line", () => {
    const e = { name: "link_down", text: "network link Ethernet 2 is down" };
    expect(eventText({ ...e, detail: { repeats: 3 } })).toBe("network link Ethernet 2 is down (and 3 more before this)");
    expect(eventText({ ...e, detail: {} })).toBe(e.text);
    expect(eventText({ ...e, detail: null })).toBe(e.text);
    expect(eventLine({ ...e, at: "", detail: { repeats: 1 } })).toBe("network link Ethernet 2 is down (and 1 more before this)");
  });

  it("doesn't add an event a refetch already brought", () => {
    const list = [ev("c"), ev("b", "2026-11-23T10:40:00Z")];
    expect(withSiteEvent(list, ev("c"))).toBe(list);
  });
});

describe("site manager status", () => {
  it("warns while running without its service for other machines", () => {
    expect(apiWarning({ running: true, apiError: "address in use (API port 29202)" })).toBe("The site runs, but other machines can't reach its service: address in use (API port 29202)");
    expect(apiWarning({ running: true })).toBeNull();
    expect(apiWarning({ running: false, apiError: "stale" })).toBeNull();
    expect(apiWarning(null)).toBeNull();
  });
  it("warns after a start from damaged site settings, until the access is set again", () => {
    const you = (role: "viewer" | "admin") => ({ access: "users" as const, role, signedIn: false, unlocked: false });
    expect(damagedWarning({ settingsDamaged: true, you: you("viewer") })).toBe(
      "The site settings were damaged, so this server started locked down: paired computers can only view. Set the access again in Security, on the server machine or signed in as a site admin, to fix it.",
    );
    expect(damagedWarning({ settingsDamaged: true, you: you("admin") })).toContain("keeping Full users is enough");
    expect(damagedWarning({ you: you("admin") })).toBeNull();
    expect(damagedWarning({ noAdminUser: true, you: you("viewer") })).toBe(
      "This site has no admin user left, so paired computers can only view. Add an admin user in Security on the server machine.",
    );
    expect(damagedWarning({ noAdminUser: true, you: you("admin") })).toContain("Add an admin user in Security.");
    expect(damagedWarning({ settingsDamaged: false, you: you("viewer") })).toBeNull();
    expect(damagedWarning(null)).toBeNull();
  });
});

describe("site name", () => {
  it("follows the server's rules: trimmed, 1–60 characters, no control characters", () => {
    expect(siteNameProblem("Grace Fellowship")).toBeNull();
    expect(siteNameProblem("  Grace Fellowship  ")).toBeNull();
    expect(siteNameProblem("")).toMatch(/name/);
    expect(siteNameProblem("   ")).toMatch(/name/);
    expect(siteNameProblem("é".repeat(60))).toBeNull();
    expect(siteNameProblem("a".repeat(61))).toMatch(/60/);
    expect(siteNameProblem("Two\nlines")).toMatch(/line breaks/);
    expect(siteNameProblem("Tab\there")).toMatch(/tabs/);
  });
});

describe("a machine's link speed", () => {
  const need = { upKbps: 0, downKbps: 0, rttMs: 500, lossPct: 5 };
  it("says speeds in kbit/s and Mbit/s", () => {
    expect(kbpsText(850)).toBe("850 kbit/s");
    expect(kbpsText(1234)).toBe("1.2 Mbit/s");
    expect(kbpsText(48_600)).toBe("49 Mbit/s");
  });
  it("says the link in one line, what it doesn't know left out", () => {
    expect(linkLine({ machine: "a", transport: "quic", upKbps: 1200, downKbps: 300, upLossPct: 0.54, rttMs: 42.6 })).toBe(
      "Link (QUIC) · up 1.2 Mbit/s, down 300 kbit/s in use · loss 0.5 % up · 43 ms round trip",
    );
    expect(linkLine({ machine: "a", transport: "websocket" })).toBe("Link (WebSocket)");
  });
  it("warns of a slow link with IDN's reasons in plain words", () => {
    expect(slowText({ machine: "a", transport: "quic" }, need)).toBeNull();
    expect(slowText({ machine: "a", transport: "quic", slow: ["rtt", "test_down"] }, need)).toBe(
      "Slow link: answers are slow (round trip over 500 ms); its last test received less than this site needs",
    );
    expect(slowText({ machine: "a", transport: "quic", slow: ["loss", "new_reason"] }, { ...need, lossPct: 2 })).toBe("Slow link: it loses data (over 2 % of packets); new_reason");
  });
  it("says what the site needs", () => {
    expect(needText(need)).toBe("This site sets no speed a machine's link must reach; a round trip over 500 ms or over 5 % loss counts as slow.");
    expect(needText({ upKbps: 5000, downKbps: 2000, rttMs: 0, lossPct: 0 })).toBe("This site needs at least 5 Mbit/s up and 2 Mbit/s down on a machine's link.");
  });
  it("says a test's result with its time", () => {
    const now = Date.parse("2026-12-16T12:00:00Z");
    const base = { startedAt: "2026-12-16T11:59:50Z", maxBytes: 16 * 1048576, maxMs: 5000, needUpKbps: 0, needDownKbps: 0 };
    expect(testLine({ ...base, state: "running" }, now)).toEqual({ text: "Testing the link… (at most 16 MiB or 5 s each way)", status: "info" });
    const done = testLine(
      { ...base, state: "done", endedAt: "2026-12-16T11:59:58Z", down: { kbps: 48_000, bytes: 16 * 1048576, ms: 2800, limitedBy: "bytes" }, up: { kbps: 9_400, bytes: 5_900_000, ms: 5000, limitedBy: "time" }, enough: false },
      now,
    );
    expect(done.text).toMatch(/^Tested Today .*: down at least 48 Mbit\/s, up 9.4 Mbit\/s · under what this site needs$/);
    expect(done.status).toBe("warn");
    const failed = testLine({ ...base, state: "failed", endedAt: "2026-12-16T11:59:52Z", error: "the link dropped" }, now);
    expect(failed.status).toBe("error");
    expect(failed.text).toMatch(/^Link test failed Today .*: the link dropped$/);
  });
});
