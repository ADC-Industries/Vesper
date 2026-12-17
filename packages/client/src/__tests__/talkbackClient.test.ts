import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TalkbackClient } from "../talkbackClient.svelte";

/** A WebSocket the test opens and closes. */
class FakeSocket {
  static all: FakeSocket[] = [];
  binaryType = "blob";
  readyState = 0;
  sent: (ArrayBuffer | string)[] = [];
  onopen: (() => void) | null = null;
  onclose: ((e: { code: number }) => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(b: ArrayBuffer | string) {
    this.sent.push(b);
  }
  /** The talk commands sent (text messages). */
  get talks(): unknown[] {
    return this.sent.filter((m) => typeof m === "string").map((m) => JSON.parse(m as string));
  }
  close() {}
}

/** Just enough of WebAudio and the microphone for the client to start. */
let process: ((e: { inputBuffer: { getChannelData(i: number): Float32Array } }) => void) | null = null;
class FakeAudioContext {
  sampleRate = 48000;
  destination = {};
  resume() {
    return Promise.resolve();
  }
  suspend() {
    return Promise.resolve();
  }
  close() {
    return Promise.resolve();
  }
  createMediaStreamSource() {
    return { connect() {}, disconnect() {} };
  }
  createScriptProcessor() {
    const node = {
      connect() {},
      disconnect() {},
      set onaudioprocess(f: typeof process) {
        process = f;
      },
    };
    return node;
  }
}

const stopped: string[] = [];
beforeEach(() => {
  FakeSocket.all = [];
  process = null;
  stopped.length = 0;
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.stubGlobal("AudioContext", FakeAudioContext);
  vi.stubGlobal("navigator", {
    mediaDevices: { getUserMedia: () => Promise.resolve({ getTracks: () => [{ stop: () => stopped.push("track") }] }) },
  });
});

afterEach(() => vi.unstubAllGlobals());

describe("TalkbackClient", () => {
  const body = (on: boolean) => (on ? { on, wedges: true } : { on });

  it("sends the microphone in 10 ms chunks and talks on the same socket while held", async () => {
    const t = new TalkbackClient(() => "http://10.0.0.5:5555/api/v1/cantor/talkback", { talkBody: body });
    await t.start();
    expect(t.on).toBe(true);
    const ws = FakeSocket.all[0]!;
    expect(ws.url).toBe("ws://10.0.0.5:5555/api/v1/cantor/talkback");
    ws.readyState = 1;
    ws.onopen?.();
    expect(t.connected).toBe(true);
    process?.({ inputBuffer: { getChannelData: () => new Float32Array(1024) } });
    expect(ws.sent).toHaveLength(2);
    expect((ws.sent[0] as ArrayBuffer).byteLength).toBe(16 + 480 * 2);
    // A quick tap: on and off go up the one socket, in order.
    t.press();
    t.press();
    t.release();
    expect(ws.talks).toEqual([{ on: true, wedges: true }, { on: false }]);
    t.press();
    t.stop();
    expect(ws.talks).toEqual([{ on: true, wedges: true }, { on: false }, { on: true, wedges: true }, { on: false }]);
    expect(stopped).toEqual(["track"]);
    expect(t.on).toBe(false);
  });

  it("talks only while connected: held before the socket opens, it talks once it does", async () => {
    const t = new TalkbackClient(() => "http://10.0.0.5:5555/api/v1/cantor/talkback", { talkBody: body });
    await t.start();
    const ws = FakeSocket.all[0]!;
    t.press();
    expect(ws.talks).toEqual([]);
    ws.readyState = 1;
    ws.onopen?.();
    expect(ws.talks).toEqual([{ on: true, wedges: true }]);
    // Released while connected: off goes up.
    t.release();
    expect(ws.talks).toEqual([{ on: true, wedges: true }, { on: false }]);
  });

  it("shows the server's refusal of a talk command", async () => {
    const t = new TalkbackClient(() => "http://10.0.0.5:5555/api/v1/cantor/talkback", { talkBody: body });
    await t.start();
    const ws = FakeSocket.all[0]!;
    ws.readyState = 1;
    ws.onopen?.();
    ws.onmessage?.({ data: JSON.stringify({ error: "Cantor's desk doesn't run" }) });
    expect(t.talkError).toBe("Cantor's desk doesn't run");
    ws.onmessage?.({ data: "{}" });
    expect(t.talkError).toBeNull();
  });

  it("is busy when the socket never opens, without claiming why", async () => {
    const t = new TalkbackClient(() => "http://10.0.0.5:5555/api/v1/cantor/talkback");
    await t.start();
    FakeSocket.all[0]!.onclose?.({ code: 1006 });
    expect(t.on).toBe(false);
    expect(t.busy).toBe(true);
    expect(t.problem).toMatch(/may be connected.*can't be reached/);
  });

  it("says when there is no microphone", async () => {
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: () => Promise.reject({ name: "NotFoundError" }) } });
    const t = new TalkbackClient(() => "http://10.0.0.5:5555/api/v1/cantor/talkback");
    await t.start();
    expect(t.on).toBe(false);
    expect(t.problem).toMatch(/No microphone/);
  });
});
