import { describe, expect, it } from "vitest";
import { talkCommand } from "./cantorApi";
import { talkBody } from "./pcAudio.svelte";

describe("talkCommand", () => {
  it("says where talk goes and dims the PA within range", () => {
    expect(talkCommand(true, { wedges: true, inEars: false, room: true }, -10)).toEqual({
      cmd: "talk",
      body: { on: true, wedges: true, in_ears: false, room: true, devices: [], dim_db: -10 },
    });
    expect(talkCommand(true, { wedges: false, inEars: false, room: false, devices: ["p1"] }).body).toEqual({
      on: true,
      wedges: false,
      in_ears: false,
      room: false,
      devices: ["p1"],
    });
    expect(talkCommand(false)).toEqual({ cmd: "talk", body: { on: false } });
    expect(talkCommand(true, undefined, -60).body).toEqual({ on: true, dim_db: -40 });
    expect(talkCommand(true, undefined, 5).body).toEqual({ on: true, dim_db: 0 });
  });
});

describe("talkBody", () => {
  it("dims the PA only when talking into the room; off is off alone", () => {
    expect(talkBody(true, { wedges: true, inEars: false, room: false }, -10)).toEqual({ on: true, wedges: true, in_ears: false, room: false, devices: [] });
    expect(talkBody(true, { wedges: false, inEars: false, room: true }, -10)).toEqual({ on: true, wedges: false, in_ears: false, room: true, devices: [], dim_db: -10 });
    expect(talkBody(false, { wedges: false, inEars: false, room: true }, -10)).toEqual({ on: false });
  });
});
