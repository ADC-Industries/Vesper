import { describe, expect, it } from "vitest";
import {
  automixCmd,
  automixWeightCmd,
  cameraChoice,
  defaultFeedback,
  feedbackBus,
  feedbackClearCmd,
  feedbackFor,
  feedbackMode,
  feedbackModeCmd,
  feedbackWarning,
  followsCmd,
  hzText,
  readStarters,
  starterCmd,
  startersDismissCmd,
} from "./live";
import { readDesk } from "./desk";
import { readBus } from "./bus";
import { readChannel } from "./channel";

describe("Cantor Live 2", () => {
  it("builds the engine's commands", () => {
    expect(automixCmd(true)).toEqual({ cmd: "desk", body: { automix: true } });
    expect(automixWeightCmd(3, 20)).toEqual({ cmd: "channel", body: { n: 3, automix_weight: 12 } });
    expect(automixWeightCmd(3, -4.4)).toEqual({ cmd: "channel", body: { n: 3, automix_weight: -4 } });
    expect(followsCmd(16, "Pulpit cam")).toEqual({ cmd: "channel", body: { n: 16, follows: "Pulpit cam" } });
    expect(followsCmd(16, "")).toEqual({ cmd: "channel", body: { n: 16, follows: "" } });
    expect(feedbackModeCmd("aux", 2, "notch")).toEqual({ cmd: "bus", body: { bus: 2, feedback: "notch" } });
    expect(feedbackModeCmd("matrix", 1, "detect")).toEqual({ cmd: "matrix", body: { matrix: 1, feedback: "detect" } });
    expect(feedbackClearCmd("aux", 2)).toEqual({ cmd: "feedback_clear", body: { bus: 2 } });
    expect(feedbackClearCmd("main", 1)).toEqual({ cmd: "feedback_clear", body: { bus: "main" } });
    expect(feedbackClearCmd("group", 3)).toEqual({ cmd: "feedback_clear", body: { group: 3 } });
    expect(starterCmd("Worship band")).toEqual({ cmd: "starter", body: { name: "Worship band" } });
    expect(startersDismissCmd()).toEqual({ cmd: "starters_dismiss", body: {} });
  });

  it("names a bus as the desk's feedback does and says a ring in words", () => {
    expect(feedbackBus("aux", 2)).toBe("aux 2");
    expect(feedbackBus("main", 1)).toBe("main");
    expect(feedbackBus("headphones", 1)).toBe("headphones");
    expect(hzText(2470)).toBe("2.47 kHz");
    expect(hzText(850)).toBe("850 Hz");
    expect(hzText(12500)).toBe("12.5 kHz");
    const list = [
      { bus: "aux 1", name: "Wedge DS", mode: "detect", rings: [2470, 630], notches: [] },
      { bus: "aux 2", name: "Wedge SR", mode: "notch", rings: [], notches: [{ hz: 630, depthDb: 9 }] },
    ];
    expect(feedbackWarning(feedbackFor(list, "aux", 1))).toBe("Feedback 2.47 kHz");
    expect(feedbackWarning(feedbackFor(list, "aux", 2))).toBeNull();
    expect(feedbackFor(list, "aux", 3)).toBeNull();
    expect(feedbackFor(undefined, "aux", 1)).toBeNull();
    expect(defaultFeedback("aux")).toBe("detect");
    expect(defaultFeedback("main")).toBe("off");
    expect(feedbackMode("notch", "main")).toBe("notch");
    expect(feedbackMode("loud", "aux")).toBe("detect");
  });

  it("reads the starters, the auto-mix, a camera followed and a bus's feedback mode", () => {
    expect(readStarters({ starters: [{ name: "Spoken service", about: "Speech" }, "Worship band", { name: " " }, 3] })).toEqual([
      { name: "Spoken service", about: "Speech" },
      { name: "Worship band", about: "" },
    ]);
    expect(readStarters(null)).toEqual([]);
    const desk = {
      settings: {
        automix: true,
        channels: [{ name: "Pulpit", automix: true, automix_weight: 3, follows: "Pulpit cam" }, { name: "Keys" }],
        aux: [{ name: "Wedge" }, { name: "Wedge 2", feedback: "notch" }],
        main: { name: "Main" },
      },
      starters: [{ name: "Worship band" }],
    };
    const d = readDesk(desk)!;
    expect(d.automix).toBe(true);
    expect(d.channels[0]).toMatchObject({ automix: true, automixWeight: 3, follows: "Pulpit cam" });
    expect(d.channels[1]).toMatchObject({ automix: false, automixWeight: 0, follows: "" });
    expect(d.aux.map((b) => b.feedback)).toEqual(["detect", "notch"]);
    expect(d.main.feedback).toBe("off");
    expect(d.starters).toEqual([{ name: "Worship band", about: "" }]);
    expect(readBus(desk, "aux", 2)?.feedback).toBe("notch");
    expect(readChannel(desk, 1)).toMatchObject({ automix: true, automixWeight: 3, follows: "Pulpit cam" });
  });

  it("offers the switcher's cameras, or says why not", () => {
    const sw = { name: "BOOTH (Transept)", cameras: ["Pulpit cam", "Wide cam"] };
    expect(cameraChoice(sw, "")).toMatchObject({ cameras: ["Pulpit cam", "Wide cam"], disabled: false });
    // A camera followed that Transept no longer has stays listed (so the choice shows).
    expect(cameraChoice(sw, "Old cam").cameras).toEqual(["Pulpit cam", "Wide cam", "Old cam"]);
    const none = cameraChoice(null, "");
    expect(none.disabled).toBe(true);
    expect(none.note).toContain("runs no switcher");
    expect(cameraChoice(undefined, "Pulpit cam")).toMatchObject({ cameras: ["Pulpit cam"], disabled: true });
  });
});
