// Cantor Live 2 on the Console: the auto-mix, a channel following a camera (audio follows
// video), the starters and feedback detection. Commands are the engine's own (`desk
// {automix}`, a channel's `automix`, `automix_weight`, `follows`; a bus's `feedback`,
// `feedback_clear`, `starter`) and Vesper's `starters_dismiss`; the switcher, the feedback and
// the new desk's offer come in Vesper's status (`CantorStatus.switcher`, `.feedback`,
// `.offerStarters`). Pure (unit tested).

import type { CantorCommand, CantorFeedback, CantorSwitcher } from "$protocol";
import { busAddress, channelCmd } from "./commands";
import type { BusKind } from "./desk";

/** Shown wherever the auto-mix is switched. */
export const AUTOMIX_HELP =
  "The auto-mix shares the level between open speech microphones: whoever is talking stays up, the others go down. For speech, not for music.";

/** Shown beside a bus's feedback setting. */
export const FEEDBACK_HELP = {
  off: "Not watched for feedback.",
  detect: "Detect only warns (here and on the bus’s strip) and changes nothing in the sound.",
  notch: "Notch cuts a narrow band at each ring (up to six). It can colour the sound, and a runaway loop still needs you: pull the fader down.",
} as const;

export type FeedbackMode = keyof typeof FEEDBACK_HELP;
export const FEEDBACK_MODES: { id: FeedbackMode; label: string }[] = [
  { id: "off", label: "Off" },
  { id: "detect", label: "Detect" },
  { id: "notch", label: "Notch" },
];

/** The engine's default feedback mode for a bus: the aux buses detect, the rest are off. */
export const defaultFeedback = (kind: BusKind): FeedbackMode => (kind === "aux" ? "detect" : "off");

/** A feedback mode as the desk keeps it (anything else: the bus's default). */
export function feedbackMode(v: unknown, kind: BusKind): FeedbackMode {
  return v === "off" || v === "detect" || v === "notch" ? v : defaultFeedback(kind);
}

export const automixCmd = (on: boolean): CantorCommand => ({ cmd: "desk", body: { automix: on } });
export const channelAutomixCmd = (n: number, on: boolean): CantorCommand => channelCmd(n, { automix: on });
/** A channel's weight in the auto-mix, dB (−12 … +12, whole dB). */
export const automixWeightCmd = (n: number, db: number): CantorCommand => channelCmd(n, { automix_weight: Math.round(Math.max(-12, Math.min(12, db))) });
/** The camera channel `n` follows ("" : none). */
export const followsCmd = (n: number, camera: string): CantorCommand => channelCmd(n, { follows: camera });
export function feedbackModeCmd(kind: BusKind, index: number, mode: FeedbackMode): CantorCommand {
  const { cmd, address } = busAddress(kind, index);
  return { cmd, body: { ...address, feedback: mode } };
}
/** Lifts bus `kind`/`index`'s notches and ends its rings (the engine's `feedback_clear`, the bus addressed as `insert` does). */
export function feedbackClearCmd(kind: BusKind, index: number): CantorCommand {
  return { cmd: "feedback_clear", body: busAddress(kind, index).address };
}
export const starterCmd = (name: string): CantorCommand => ({ cmd: "starter", body: { name } });
export const startersDismissCmd = (): CantorCommand => ({ cmd: "starters_dismiss", body: {} });

/** The bus as the desk's feedback names it (`main`, `aux 2`, `group 1`, `matrix 3`, `fx 1`, `stream`, `headphones`). */
export function feedbackBus(kind: BusKind, index: number): string {
  return kind === "main" || kind === "stream" || kind === "headphones" ? kind : `${kind} ${index}`;
}

/** Bus `kind`/`index`'s feedback in the status, if it rings or holds notches. */
export function feedbackFor(list: readonly CantorFeedback[] | undefined, kind: BusKind, index: number): CantorFeedback | null {
  const key = feedbackBus(kind, index);
  return list?.find((f) => f.bus === key) ?? null;
}

/** A frequency in words: "850 Hz", "2.47 kHz", "12.5 kHz". */
export function hzText(hz: number): string {
  if (hz < 1000) return `${Math.round(hz)} Hz`;
  const k = hz / 1000;
  return `${k >= 10 ? Math.round(k * 10) / 10 : Math.round(k * 100) / 100} kHz`;
}

/** A ringing bus's warning: "Feedback 2.47 kHz" (the loudest ring), or null. */
export function feedbackWarning(f: CantorFeedback | null): string | null {
  const hz = f?.rings[0];
  return hz === undefined ? null : `Feedback ${hzText(hz)}`;
}

/** A starter the desk offers: its name and what it brings, in words. */
export interface Starter {
  name: string;
  about: string;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);

/** The starters in the desk's state (`starters`: objects with a name and what each brings, or names). */
export function readStarters(desk: unknown): Starter[] {
  const list = isObj(desk) && Array.isArray(desk.starters) ? desk.starters : [];
  const out: Starter[] = [];
  for (const s of list) {
    if (typeof s === "string" && s.trim()) out.push({ name: s.trim(), about: "" });
    else if (isObj(s) && typeof s.name === "string" && s.name.trim()) {
      const about = [s.about, s.brings, s.description, s.what].find((v): v is string => typeof v === "string") ?? "";
      out.push({ name: s.name.trim(), about });
    }
  }
  return out;
}

/** The snapshot the server keeps of the desk before starter `name` (its first choice). */
export const beforeStarterName = (name: string) => `Before ${name.trim()}`;

/** Channel `n`'s camera control: what it shows and whether it can be used. */
export function cameraChoice(switcher: CantorSwitcher | null | undefined, follows: string): { cameras: string[]; disabled: boolean; note: string } {
  if (!switcher) {
    return {
      cameras: follows ? [follows] : [],
      disabled: true,
      note: follows ? `Follows “${follows}”, but this server runs no switcher now: the channel stays up. Turn Transept on to switch it with the camera.` : "This server runs no switcher (Transept is off), so a channel can’t follow a camera.",
    };
  }
  const cameras = follows && !switcher.cameras.includes(follows) ? [...switcher.cameras, follows] : switcher.cameras;
  return {
    cameras,
    disabled: false,
    note: switcher.cameras.length ? "The channel opens while its camera is on air and closes when it isn’t." : "Transept has no cameras yet.",
  };
}
