// Vesper Camera's line, list and switch on Home (synthetic data).

import { describe, expect, it } from "vitest";
import { LauncherApi, type Fetch } from "./api";
import { CameraUi, cameraChoices, cameraFixed, cameraLine } from "./camera.svelte";
import type { CameraView } from "./types";

const MAIN = { id: "1", name: "Main screen", source: "BOOTH (Vesper Main)" };
const STAGE = { id: "2", name: "Stage", source: "BOOTH (Vesper Stage)" };
const view = (over: Partial<CameraView> = {}): CameraView => ({ name: "Vesper Camera", on: false, picture: null, pictures: [MAIN, STAGE], state: "off", retry: false, ...over });

describe("Vesper Camera on Home", () => {
  it("says in one line how it stands", () => {
    expect(cameraLine(view()).text).toMatch(/^Off\. Turn it on/);
    expect(cameraLine(view({ pictures: [], empty: "Nothing is sent." }))).toEqual({ text: "Nothing is sent.", tone: "off" });
    expect(cameraLine(view({ on: true, state: "settingUp" })).tone).toBe("work");
    expect(cameraLine(view({ on: true, state: "starting" })).text).toBe("Starting…");
    // (The name this PC's camera has in Zoom's list.)
    expect(cameraLine(view({ on: true, state: "ready", name: "Vesper Camera" }))).toEqual({ text: "Ready. Choose Vesper Camera in Zoom or Teams.", tone: "ok" });
    expect(cameraLine(view({ on: true, state: "problem", problem: "The camera stopped." }))).toEqual({ text: "The camera stopped.", tone: "bad" });
    expect(cameraLine(view({ unsupported: "Needs Windows 11." })).text).toBe("Needs Windows 11.");
  });

  it("keeps the chosen picture in the list while it isn't sent", () => {
    expect(cameraChoices(view({ picture: MAIN }))).toEqual([MAIN, STAGE]);
    expect(cameraChoices(view({ picture: MAIN, pictures: [STAGE] })).map((p) => p.name)).toEqual(["Stage", "Main screen (not sent)"]);
  });

  it("has a dead switch only when there is nothing to turn on", () => {
    expect(cameraFixed(view())).toBe(false);
    expect(cameraFixed(view({ pictures: [] }))).toBe(true);
    expect(cameraFixed(view({ unsupported: "Needs Windows 11." }))).toBe(true);
    // On, it can always be turned off.
    expect(cameraFixed(view({ on: true, pictures: [] }))).toBe(false);
  });

  it("sends the change and shows the answer, or why it didn't happen", async () => {
    const sent: unknown[] = [];
    const answers: [number, unknown][] = [
      [200, view({ on: true, state: "starting", picture: MAIN })],
      [409, { error: { code: "conflict", message: "that picture isn't being sent any more: choose another" } }],
    ];
    const fetcher: Fetch = async (url, init) => {
      sent.push([init?.method, url, JSON.parse(String(init?.body))]);
      const [status, body] = answers.shift()!;
      return new Response(JSON.stringify(body), { status });
    };
    const cam = new CameraUi(new LauncherApi("", fetcher));
    await cam.change({ on: true });
    expect(cam.view?.picture?.id).toBe("1");
    await cam.change({ picture: "9" });
    expect(cam.failed).toMatch(/choose another/);
    expect(cam.view?.on).toBe(true);
    expect(sent).toEqual([
      ["PUT", "/launcher/v1/camera", { on: true }],
      ["PUT", "/launcher/v1/camera", { picture: "9" }],
    ]);
  });
});
