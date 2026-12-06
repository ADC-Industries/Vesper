import { describe, expect, it } from "vitest";
import { channelKey, channelOptions, deviceStatus, modeOptions, routesFor } from "./audioInputs";

describe("audio input channels", () => {
  it("maps choices to routes and back", () => {
    expect(routesFor("mono:2")).toEqual([
      { source: 2, dest: 0 },
      { source: 2, dest: 1 },
    ]);
    expect(routesFor("stereo:0")).toEqual([
      { source: 0, dest: 0 },
      { source: 1, dest: 1 },
    ]);
    for (const k of ["mono:0", "mono:5", "stereo:0", "stereo:2"]) expect(channelKey(routesFor(k))).toBe(k);
    expect(channelKey(undefined)).toBe("stereo:0");
    expect(channelKey([{ source: 3, dest: 0 }])).toBe("custom");
  });

  it("offers each channel and each pair of the device", () => {
    expect(channelOptions(4, "mono:0").map((o) => o.label)).toEqual(["1 (mono)", "2 (mono)", "3 (mono)", "4 (mono)", "1 + 2 (stereo)", "3 + 4 (stereo)"]);
    expect(channelOptions(1, "mono:0").map((o) => o.value)).toEqual(["mono:0"]);
    // A choice beyond the device's channels (another device, unplugged) stays listed.
    expect(channelOptions(2, "mono:7").at(-1)).toEqual({ value: "mono:7", label: "8 (mono)" });
    expect(channelOptions(null, "custom").at(-1)?.label).toBe("Custom routing");
  });

  it("says what the device does", () => {
    expect(deviceStatus("running", null)).toEqual({ cls: "ok", text: "Running" });
    expect(deviceStatus("missing", "hw:CARD=USB: no such device").text).toMatch(/^Not available: hw:CARD=USB/);
    expect(deviceStatus("unbound", null).cls).toBe("off");
  });

  it("offers Off and On; an Auto mode is shown, not offered", () => {
    expect(modeOptions(undefined).map((o) => o.value)).toEqual(["off", "on"]);
    expect(modeOptions("on").map((o) => o.value)).toEqual(["off", "on"]);
    const auto = modeOptions("autoOff").at(-1);
    expect(auto).toEqual({ value: "autoOff", label: "Auto (not supported yet)", disabled: true });
  });
});
