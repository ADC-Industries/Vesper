import { describe, expect, it } from "vitest";
import type { SceneLayer } from "$protocol";
import { MULTIVIEW_LAYOUTS, THUMB_POLL_MS, THUMB_SETTLE_MS, ThumbFetcher, ThumbPoller, checkOnly, layoutLabel, sceneLook, thumbPath, type ThumbIo, type Timers } from "./sceneThumb";

/** Timers run by hand: `advance(ms)` fires what is due. */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const due = new Map<number, { at: number; f: () => void }>();
  const timers: Timers = {
    set: (f, ms) => {
      const id = next++;
      due.set(id, { at: now + ms, f });
      return id;
    },
    clear: (h) => void due.delete(h as number),
  };
  function advance(ms: number) {
    const end = now + ms;
    for (;;) {
      const first = [...due.entries()].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
      if (!first) break;
      due.delete(first[0]);
      now = first[1].at;
      first[1].f();
    }
    now = end;
  }
  return { timers, advance, pending: () => due.size };
}

const colour = (c: string): SceneLayer => ({ source: { kind: "colour", colour: c } });

describe("scene thumbnails", () => {
  it("asks at once on screen, then every poll while shown, never off screen", () => {
    const t = fakeTimers();
    const asked: number[] = [];
    const p = new ThumbPoller((v) => asked.push(v), t.timers);
    t.advance(10_000);
    expect(asked).toEqual([]);
    p.visible(true);
    expect(asked).toEqual([1]);
    t.advance(THUMB_POLL_MS - 1);
    expect(asked).toEqual([1]);
    t.advance(1);
    expect(asked).toEqual([1, 2]);
    p.visible(false);
    t.advance(THUMB_POLL_MS * 5);
    expect(asked).toEqual([1, 2]);
    expect(t.pending()).toBe(0);
    p.visible(true);
    expect(asked).toEqual([1, 2, 3]);
    p.stop();
    t.advance(THUMB_POLL_MS * 2);
    expect(asked).toEqual([1, 2, 3]);
  });

  it("asks again once a run of changes settles", () => {
    const t = fakeTimers();
    const asked: number[] = [];
    const p = new ThumbPoller((v) => asked.push(v), t.timers);
    p.visible(true);
    for (let i = 0; i < 5; i++) {
      t.advance(THUMB_SETTLE_MS - 100);
      p.changed();
    }
    expect(asked).toEqual([1]);
    t.advance(THUMB_SETTLE_MS);
    expect(asked).toEqual([1, 2]);
    // The poll goes on from there.
    t.advance(THUMB_POLL_MS);
    expect(asked).toEqual([1, 2, 3]);
  });

  it("ignores changes off screen", () => {
    const t = fakeTimers();
    const asked: number[] = [];
    const p = new ThumbPoller((v) => asked.push(v), t.timers);
    p.changed();
    t.advance(THUMB_POLL_MS);
    expect(asked).toEqual([]);
  });

  it("follows layers and the global layers, not over a camera's scene", () => {
    const g = [colour("#ff0000")];
    const made = { layers: [colour("#000000")] };
    expect(sceneLook(made, g)).not.toBe(sceneLook(made, []));
    expect(sceneLook({ ...made, layers: [colour("#111111")] }, g)).not.toBe(sceneLook(made, g));
    const cam = { ...made, camera: "cam-1" };
    expect(sceneLook(cam, g)).toBe(sceneLook(cam, []));
  });

  it("names the scene's thumbnail route", () => {
    expect(thumbPath("scene 1")).toBe("/transept/scenes/scene%201/thumbnail");
  });
});

describe("multiview layouts", () => {
  it("offers each layout once, the default first", () => {
    expect(MULTIVIEW_LAYOUTS.map((l) => l.value)).toEqual(["all", "scenes", "cameras", "buses"]);
    expect(layoutLabel(undefined)).toBe("Everything");
    expect(layoutLabel("buses")).toBe("Preview and Program");
  });
});

describe("a thumbnail fetched with its tag", () => {
  it("asks again with If-None-Match: a 304 keeps the picture, a new one replaces it, a failure clears it", async () => {
    const sent: (string | null)[] = [];
    const answers: Response[] = [];
    let made = 0;
    const revoked: string[] = [];
    const io: ThumbIo = {
      fetch: async (_url, init) => {
        sent.push((init.headers as Record<string, string>)["If-None-Match"] ?? null);
        return answers.shift()!;
      },
      objectUrl: () => `blob:${++made}`,
      revoke: (u) => void revoked.push(u),
    };
    const jpeg = (tag: string) => new Response(new Blob([new Uint8Array([0xff, 0xd8])]), { status: 200, headers: { ETag: tag } });
    const f = new ThumbFetcher(io);
    answers.push(jpeg('"1"'));
    expect(await f.load("http://box/t")).toBe("new");
    expect(f.url).toBe("blob:1");
    answers.push(new Response(null, { status: 304 }));
    expect(await f.load("http://box/t")).toBe("same");
    expect(f.url).toBe("blob:1");
    answers.push(jpeg('"2"'));
    expect(await f.load("http://box/t")).toBe("new");
    expect(f.url).toBe("blob:2");
    expect(revoked).toEqual(["blob:1"]);
    answers.push(new Response("{}", { status: 409 }));
    expect(await f.load("http://box/t")).toBe("none");
    expect(f.url).toBeNull();
    // The first asks without a tag, then each with the last one; after a failure, none again.
    answers.push(jpeg('"3"'));
    await f.load("http://box/t");
    expect(sent).toEqual([null, '"1"', '"1"', '"2"', null]);
  });
});

describe("the multiview layout's radios", () => {
  it("a refused choice is unticked again: the layout in use is ticked", () => {
    const radios = MULTIVIEW_LAYOUTS.map((l) => ({ value: l.value as string, checked: l.value === "all" }));
    // The click ticked "buses"; the server refused it.
    for (const r of radios) r.checked = r.value === "buses";
    checkOnly(radios, "all");
    expect(radios.filter((r) => r.checked).map((r) => r.value)).toEqual(["all"]);
  });
});
