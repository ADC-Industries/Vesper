import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The desktop shell, with listings and file reads the test resolves by hand.
const shellCalls = vi.hoisted(() => ({
  lists: [] as ((v: { name: string; size: number; modifiedMs: number }[]) => void)[],
  reads: [] as ((v: { name: string; title: string | null; data: number[] } | null) => void)[],
}));

vi.mock("../tauri", () => ({
  isTauri: () => true,
  listDownloads: () => new Promise((r) => shellCalls.lists.push(r)),
  downloadedSong: () => new Promise((r) => shellCalls.reads.push(r)),
}));
vi.mock("./session.svelte", () => ({ session: { conn: {} } }));
vi.mock("./shell.svelte", () => ({ shell: {} }));

const { songSelectWatch } = await import("./songselectWatch.svelte");


describe("SongSelect Downloads watcher (R8 H04-4, R2-3)", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    shellCalls.lists.length = 0;
    shellCalls.reads.length = 0;
  });
  afterEach(() => {
    songSelectWatch.set(false);
    vi.useRealTimers();
  });

  it("runs one polling loop when switched off and on during a poll", async () => {
    songSelectWatch.set(true);
    expect(shellCalls.lists.length).toBe(1);
    // Off and on again while the first listing is in flight.
    songSelectWatch.set(false);
    songSelectWatch.set(true);
    songSelectWatch.start(); // a remount
    // The old poll ends half an interval later.
    await vi.advanceTimersByTimeAsync(1500);
    shellCalls.lists[0]!([]);
    // For four intervals, each listing answered at once: one loop lists four times.
    const before = shellCalls.lists.length;
    let answered = 1;
    for (let t = 0; t < 12000; t += 250) {
      await vi.advanceTimersByTimeAsync(250);
      while (answered < shellCalls.lists.length) shellCalls.lists[answered++]!([]);
    }
    expect(shellCalls.lists.length - before).toBeLessThanOrEqual(4);
  });

  it("shows no song read after the switch went off", async () => {
    songSelectWatch.set(true);
    shellCalls.lists[0]!([]); // the baseline listing
    await vi.advanceTimersByTimeAsync(3000);
    const file = { name: "song.txt", size: 10, modifiedMs: 0 };
    shellCalls.lists[1]!([file]);
    await vi.advanceTimersByTimeAsync(3000);
    shellCalls.lists[2]!([file]); // the same size twice and settled: read it
    await vi.advanceTimersByTimeAsync(0);
    expect(shellCalls.reads.length).toBe(1);
    songSelectWatch.set(false);
    shellCalls.reads[0]!({ name: "song.txt", title: "Harbour Lights", data: [] });
    await vi.advanceTimersByTimeAsync(0);
    expect(songSelectWatch.found).toEqual([]);
  });
});
