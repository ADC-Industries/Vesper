import { describe, expect, it, vi } from "vitest";
import { MosaicClient } from "../mosaic";
import type { RestClient } from "@vesper/client";

describe("mosaic client", () => {
  it("identifies and puts test patterns on one screen, one box or every box", async () => {
    const request = vi.fn().mockResolvedValue(undefined);
    const c = new MosaicClient({ request } as unknown as RestClient);
    await c.identify("fp a", 2);
    await c.identifyBox("fp a");
    await c.testPatternBox("fp a", { on: true, seconds: 30 });
    await c.testPattern("fp a", 1, { on: false });
    await c.identifyAll();
    expect(request.mock.calls).toEqual([
      ["POST", "/mosaic/boxes/fp%20a/screens/2/identify", {}],
      ["POST", "/mosaic/boxes/fp%20a/identify", {}],
      ["POST", "/mosaic/boxes/fp%20a/test-pattern", { on: true, seconds: 30 }],
      ["POST", "/mosaic/boxes/fp%20a/screens/1/test-pattern", { on: false }],
      ["POST", "/mosaic/identify", {}],
    ]);
  });

  it("asks a box for its sound cards", async () => {
    const request = vi.fn().mockResolvedValue({ devices: [] });
    const c = new MosaicClient({ request } as unknown as RestClient);
    expect(await c.soundDevices("fp a")).toEqual({ devices: [] });
    expect(request.mock.calls).toEqual([["GET", "/mosaic/boxes/fp%20a/sound/devices"]]);
  });
});
