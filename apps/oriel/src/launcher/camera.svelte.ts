// Vesper Camera on Home: the switch, what it shows and how it stands, from the Launcher
// (`/launcher/v1/camera`), asked again every two seconds while Home is shown.

import type { CameraPicture } from "$protocol";
import type { LauncherApi } from "./api";
import { errorWords } from "./logic";
import type { CameraView } from "./types";

const POLL_MS = 2000;

/** The one line under the camera: how it stands, or what to do. */
export function cameraLine(v: CameraView): { text: string; tone: "ok" | "work" | "bad" | "off" } {
  if (v.unsupported) return { text: v.unsupported, tone: "off" };
  if (!v.on) return { text: v.empty ?? "Off. Turn it on to show a Vesper picture in Zoom, Teams or a web browser.", tone: "off" };
  switch (v.state) {
    case "settingUp":
      return { text: "Setting up the camera. This can take a few minutes.", tone: "work" };
    case "ready":
      return { text: `Ready. Choose ${v.name} in Zoom or Teams.`, tone: "ok" };
    case "problem":
      return { text: v.problem ?? "The camera doesn't work right now.", tone: "bad" };
    default:
      return { text: "Starting…", tone: "work" };
  }
}

/** The list to choose from; the chosen picture stays in it while it isn't sent. */
export function cameraChoices(v: CameraView): CameraPicture[] {
  const p = v.picture;
  if (!p || v.pictures.some((x) => x.id === p.id)) return v.pictures;
  return [...v.pictures, { ...p, name: `${p.name} (not sent)` }];
}

/** Whether the switch does nothing now: this PC can't have the camera, or there is nothing to show. */
export const cameraFixed = (v: CameraView): boolean => !!v.unsupported || (!v.on && !cameraChoices(v).length);

export class CameraUi {
  /** What the Launcher said last (null: nothing yet). */
  view = $state.raw<CameraView | null>(null);
  busy = $state(false);
  /** Why the last change didn't happen. */
  failed = $state<string | null>(null);

  private timer: ReturnType<typeof setInterval> | undefined;
  /** Counts the reads and changes: an answer older than the newest one is dropped. */
  private seq = 0;

  constructor(private readonly api: LauncherApi) {}

  open(): void {
    void this.load();
    this.timer = setInterval(() => void this.load(), POLL_MS);
  }

  close(): void {
    clearInterval(this.timer);
    this.seq++;
  }

  async load(): Promise<void> {
    if (this.busy) return;
    const n = ++this.seq;
    try {
      const v = await this.api.call<CameraView>("GET", "/camera");
      if (n === this.seq) this.view = v;
    } catch {
      // (The window says itself when the Launcher doesn't answer.)
    }
  }

  /** The switch, another picture, or (`on` while it is on) another try. */
  async change(c: { on?: boolean; picture?: string }): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.failed = null;
    const n = ++this.seq;
    try {
      const v = await this.api.call<CameraView>("PUT", "/camera", c);
      if (n === this.seq) this.view = v;
    } catch (e) {
      this.failed = errorWords(e);
    } finally {
      this.busy = false;
    }
  }
}
