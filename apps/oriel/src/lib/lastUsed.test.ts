import { describe, expect, it } from "vitest";
import { LiveUses, liveUseIds, stampOf, type LiveParts } from "./lastUsed";

const slide = (presentation: string, playlist?: string) => ({
  presentation,
  presentationName: "Synthetic Song",
  slide: "s1",
  slideIndex: 0,
  section: "sec1",
  sectionName: "Verse",
  playlist: playlist ? { playlist, item: "item1" } : null,
});

const layer = (asset: string) => ({ asset, name: "Synthetic file", kind: "video" as const, online: true, playback: { state: "playing" as const, position: 0, duration: null, loop: false, rate: 1, hw: false } });

const state = (s: Partial<{ slide: string; slidePl: string; ann: string; audioPl: string; media: string; fg: string; audio: string }>): LiveParts => ({
  layers: {
    slide: s.slide ? slide(s.slide, s.slidePl) : null,
    announcements: s.ann ? slide(s.ann) : null,
    media: s.media ? layer(s.media) : null,
    foreground: s.fg ? layer(s.fg) : null,
    audio: s.audio ? layer(s.audio) : null,
  },
  audio: { playlist: s.audioPl ? { playlist: s.audioPl, item: "a1" } : null },
});

describe("liveUseIds", () => {
  it("takes the slide layers' presentations, their playlists and the audio playlist", () => {
    expect(liveUseIds(state({ slide: "p2", slidePl: "pl1", ann: "p1", audioPl: "pl9" }))).toEqual(["p1", "p2", "pl1", "pl9"]);
    expect(liveUseIds(state({ slide: "p1", ann: "p1" }))).toEqual(["p1"]);
    expect(liveUseIds(state({}))).toEqual([]);
    // The media, slide-media and audio layers' files.
    expect(liveUseIds(state({ media: "m1", fg: "m2", audio: "m3", slide: "p1" }))).toEqual(["m1", "m2", "m3", "p1"]);
    expect(liveUseIds(state({ media: "m1", fg: "m1" }))).toEqual(["m1"]);
    expect(liveUseIds(null)).toEqual([]);
  });
});

describe("stampOf", () => {
  it("is the server's form, whole seconds", () => {
    expect(stampOf(new Date(Date.UTC(2026, 11, 17, 9, 5, 7, 431)))).toBe("2026-12-17T09:05:07Z");
  });
});

describe("LiveUses", () => {
  const T1 = "2026-12-17T10:00:00Z";
  const T2 = "2026-12-17T10:05:00Z";
  const T3 = "2026-12-17T10:09:00Z";

  it("does not stamp what was already live in the first state", () => {
    const u = new LiveUses();
    expect(u.observe(["p1", "pl1"], T1)).toBe(false);
    expect(u.at("p1", "2026-12-01T08:00:00Z")).toBe("2026-12-01T08:00:00Z");
    expect(u.at("p1", undefined)).toBeUndefined();
  });

  it("stamps what goes live, once per going live", () => {
    const u = new LiveUses();
    u.observe([], T1);
    expect(u.observe(["p1", "pl1"], T2)).toBe(true);
    expect(u.at("p1", undefined)).toBe(T2);
    expect(u.at("pl1", null)).toBe(T2);
    // Still live (the next slide of the same song): no new stamp.
    expect(u.observe(["p1", "pl1"], T3)).toBe(false);
    expect(u.at("p1", undefined)).toBe(T2);
    // Another song from the same playlist: only the song is new.
    expect(u.observe(["p2", "pl1"], T3)).toBe(true);
    expect(u.at("p2", undefined)).toBe(T3);
    expect(u.at("pl1", undefined)).toBe(T2);
    // Back to the first song: it went live again.
    expect(u.observe(["p1", "pl1"], T3)).toBe(true);
    expect(u.at("p1", undefined)).toBe(T3);
  });

  it("keeps the later of its stamp and the server's time", () => {
    const u = new LiveUses();
    u.observe([], T1);
    u.observe(["p1"], T2);
    expect(u.at("p1", "2026-12-17T09:00:00Z")).toBe(T2);
    expect(u.at("p1", "2026-12-17T11:00:00Z")).toBe("2026-12-17T11:00:00Z");
    expect(u.at("other", T1)).toBe(T1);
  });

  it("only records after a gap in the state (reconnecting)", () => {
    const u = new LiveUses();
    u.observe([], T1);
    expect(u.observe(null, T2)).toBe(false);
    // Live when the state came back: the server counted it, maybe while this client was away.
    expect(u.observe(["p1"], T2)).toBe(false);
    expect(u.at("p1", undefined)).toBeUndefined();
    expect(u.observe(["p1", "p2"], T3)).toBe(true);
    expect(u.at("p2", undefined)).toBe(T3);
  });

  it("replaces its stamps on change, so a $state.raw holder sees it", () => {
    const u = new LiveUses();
    u.observe([], T1);
    const before = u.stamps;
    u.observe(["p1"], T2);
    expect(u.stamps).not.toBe(before);
    const after = u.stamps;
    u.observe(["p1"], T3);
    expect(u.stamps).toBe(after);
  });
});
