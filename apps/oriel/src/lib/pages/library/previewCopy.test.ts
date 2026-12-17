import { describe, expect, it } from "vitest";
import type { PreviewCopies } from "$protocol";
import { RestClient } from "@vesper/client";
import { CodexClient } from "../../server/codex";
import { copiesShown, formatBytes, hasPreviewCopy, libraryItemId, makerLine, videoSource } from "./previewCopy";

const API = "http://show:5555/api/v1";

describe("preview copies: what the Library plays", () => {
  it("knows a library item, and only those have copies", () => {
    expect(libraryItemId({ location: { type: "library", id: "00000000000000a1", sha256: "0".repeat(64) } })).toBe("00000000000000a1");
    expect(libraryItemId({ location: { type: "managed", sha256: "0".repeat(64) } })).toBeNull();
    expect(libraryItemId({ location: { type: "unresolved" } })).toBeNull();
  });

  it("plays the copy when there is one, else the original; waits for the answer", () => {
    expect(videoSource("orig", "copy", true)).toEqual({ src: "copy", copy: true });
    expect(videoSource("orig", "copy", false)).toEqual({ src: "orig", copy: false });
    expect(videoSource("orig", "copy", null)).toBeNull();
    expect(videoSource("orig", null, null)).toEqual({ src: "orig", copy: false });
    expect(videoSource(null, "copy", false)).toBeNull();
    expect(videoSource(null, null, null)).toBeNull();
  });

  it("asks with HEAD: 2xx is a copy, 404 or no answer is none", async () => {
    const seen: string[] = [];
    const answer = (status: number) =>
      (async (url: string, init: RequestInit = {}) => {
        seen.push(`${init.method} ${url}`);
        return new Response(null, { status });
      }) as unknown as typeof fetch;
    expect(await hasPreviewCopy("u", answer(206))).toBe(true);
    expect(await hasPreviewCopy("u", answer(404))).toBe(false);
    expect(await hasPreviewCopy("u", answer(503))).toBe(false);
    expect(seen[0]).toBe("HEAD u");
    const down = (async () => {
      throw new TypeError("fetch failed");
    }) as unknown as typeof fetch;
    expect(await hasPreviewCopy("u", down)).toBe(false);
  });

  it("stops waiting for the answer after a while, so Play takes the original", async () => {
    let aborted = false;
    const never = ((_url: string, init: RequestInit = {}) =>
      new Promise<Response>(() => {
        init.signal?.addEventListener("abort", () => (aborted = true));
      })) as unknown as typeof fetch;
    expect(await hasPreviewCopy("u", never, undefined, 20)).toBe(false);
    expect(aborted).toBe(true);
    // The caller's own abort still reaches the request (long before the timeout).
    const abortable = ((_url: string, init: RequestInit = {}) =>
      new Promise<Response>((_resolve, reject) => {
        init.signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
      })) as unknown as typeof fetch;
    const ctl = new AbortController();
    const asked = hasPreviewCopy("u", abortable, ctl.signal, 60_000);
    ctl.abort();
    expect(await asked).toBe(false);
  });

  it("builds the copy's URL with the token, and the settings' requests", async () => {
    const calls: { method: string; url: string; body?: unknown }[] = [];
    const st: PreviewCopies = { on: false, height: 540, kbps: 1500, maker: "off", copies: 0, bytes: 0 };
    const fetch = (async (url: string, init: RequestInit = {}) => {
      calls.push({ method: init.method ?? "GET", url, body: init.body ? JSON.parse(String(init.body)) : undefined });
      return new Response(JSON.stringify(st), { status: 200 });
    }) as unknown as typeof globalThis.fetch;
    const c = new CodexClient(new RestClient({ baseUrl: "http://show:5555", token: () => "key", fetch }));
    expect(c.libraryPreviewUrl("a 1")).toBe(`${API}/codex/library/a%201/preview?token=key`);
    expect(await c.previewCopies()).toEqual(st);
    await c.setPreviewCopies(false);
    expect(calls.map((x) => `${x.method} ${x.url}`)).toEqual([`GET ${API}/codex/previews`, `PUT ${API}/codex/previews`]);
    expect(calls[1]!.body).toEqual({ on: false });
  });
});

describe("preview copies: Settings ▸ Media's line", () => {
  const base: PreviewCopies = { on: true, height: 540, kbps: 1500, maker: "working", copies: 12, bytes: 340_000_000 };

  it("says what the maker does and the space the copies take", () => {
    expect(makerLine(base)).toEqual({ text: "Making copies: at most 540 lines, about 1.5 Mb/s · 12 copies, 340 MB", problem: false });
    expect(makerLine({ ...base, copies: 1, bytes: 2_400_000 }).text).toContain("1 copy, 2 MB");
    expect(makerLine({ ...base, on: false, maker: "off", copies: 0, bytes: 0 })).toEqual({ text: "Off: no new copies are made · no copies yet", problem: false });
  });

  it("names the missing program in plain words", () => {
    const l = makerLine({ ...base, maker: "waiting", error: "no ffmpeg in IDN's programs folder (/usr/lib/vesper/idn/bin) or on the PATH" });
    expect(l.problem).toBe(true);
    expect(l.text).toMatch(/^Not making copies: FFmpeg's ffmpeg program isn't on this box\./);
    expect(l.text).toContain("(no ffmpeg in IDN's programs folder");
    expect(makerLine({ ...base, maker: "waiting", error: "no ffprobe on the PATH" }).text).toContain("FFmpeg's ffprobe program");
    expect(makerLine({ ...base, maker: "waiting" }).text).toContain("a program it needs is missing");
  });

  it("shows an error once asking fails, not the last answer (bug run 6)", () => {
    expect(copiesShown({ st: base })).toEqual({ st: base, elsewhere: null, problem: null });
    expect(copiesShown({ problem: "the media library isn't open on this box" })).toEqual({ st: null, elsewhere: null, problem: "the media library isn't open on this box" });
    expect(copiesShown({ elsewhere: "Synthetic Codex Box" })).toEqual({ st: null, elsewhere: "Synthetic Codex Box", problem: null });
  });

  it("formats bytes", () => {
    expect([formatBytes(512), formatBytes(4_000), formatBytes(340_000_000), formatBytes(1_230_000_000)]).toEqual(["512 B", "4 kB", "340 MB", "1.2 GB"]);
  });
});
