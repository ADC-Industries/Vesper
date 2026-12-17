import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MonitorClient } from "../monitorClient.svelte";

/** A WebSocket the test opens and closes. */
class FakeSocket {
  static all: FakeSocket[] = [];
  binaryType = "blob";
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onclose: ((e: { code: number }) => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  close() {}
}

/** Just enough of WebAudio for the client to start. */
class FakeAudioContext {
  currentTime = 0;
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
  createGain() {
    return { gain: { value: 1, setTargetAtTime() {} }, connect() {} };
  }
}

beforeEach(() => {
  FakeSocket.all = [];
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.stubGlobal("AudioContext", FakeAudioContext);
});

afterEach(() => vi.unstubAllGlobals());

describe("MonitorClient", () => {
  it("turns off on a 4003 and back on when resumed", () => {
    const m = new MonitorClient(() => "http://10.0.0.5:5555/api/v1/transept/sound/monitor", { volumeKey: "test.monitorVolume" });
    m.start();
    expect(m.on).toBe(true);
    expect(FakeSocket.all).toHaveLength(1);
    FakeSocket.all[0]!.onclose?.({ code: 4003 });
    expect(m.on).toBe(false);
    expect(FakeSocket.all).toHaveLength(1);
    m.resume();
    expect(m.on).toBe(true);
    expect(FakeSocket.all).toHaveLength(2);
    // Resuming while on, or after the operator turned it off, does nothing.
    m.resume();
    expect(FakeSocket.all).toHaveLength(2);
    m.stop();
    m.resume();
    expect(m.on).toBe(false);
    expect(FakeSocket.all).toHaveLength(2);
    m.dispose();
  });
});
