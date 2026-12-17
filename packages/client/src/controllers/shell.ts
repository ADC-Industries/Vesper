// Settings ▸ Controllers' desktop-shell side (the shared `vesper-controllers` crate behind each
// app's Tauri commands): the connected Stream Decks and MIDI inputs, their events, key images,
// brightness, the inputs opened and pad lights. Everything degrades to nothing in a browser.

import { isTauri } from "../tauri";
import type { DeckInfo, KeyFace, MidiMessage } from "./mapping";

async function invokeShell<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

/** The connected Stream Decks and MIDI inputs (`vesper_controllers::Snapshot`). */
export interface ControllersSnapshot {
  decks: DeckInfo[];
  /** MIDI inputs; `feedback`: an output of the same name lights its pads; `listening`: the app
   *  has it open (see `midiListen`). */
  midi: { name: string; feedback: boolean; listening: boolean }[];
  /** Why Stream Decks can't be used (a deck found but not opened). */
  deckProblem: string | null;
  midiProblem: string | null;
}

export const NO_CONTROLLERS: ControllersSnapshot = { decks: [], midi: [], deckProblem: null, midiProblem: null };

/** The controllers connected now (the shell starts looking for them on the first call); null
 *  in a browser. */
export async function controllersList(): Promise<ControllersSnapshot | null> {
  if (!isTauri()) return null;
  return invokeShell<ControllersSnapshot>("controllers_list");
}

/** Follows the shell's controller events. Returns the cleanup; nothing happens in a browser. */
export async function onControllers(on: {
  changed: (s: ControllersSnapshot) => void;
  key: (e: { device: string; key: number; down: boolean }) => void;
  midi: (e: { port: string; message: MidiMessage }) => void;
}): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  const offs = await Promise.all([
    listen<ControllersSnapshot>("controllers-changed", (e) => on.changed(e.payload)),
    listen<{ device: string; key: number; down: boolean }>("streamdeck-key", (e) => on.key(e.payload)),
    listen<{ port: string; message: MidiMessage }>("midi-message", (e) => on.midi(e.payload)),
  ]);
  return () => offs.forEach((off) => off());
}

/** What a deck's keys show (the shell redraws only the keys that changed). */
export async function streamdeckSetKeys(device: string, keys: KeyFace[]): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("streamdeck_set_keys", { device, keys });
}

/** A deck's brightness, 0–100 %. */
export async function streamdeckBrightness(device: string, percent: number): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("streamdeck_brightness", { device, percent: Math.round(percent) });
}

/** The MIDI inputs the app opens (null: every input). On Windows an open input is the app's
 *  alone, so only the inputs the mappings use are opened, or every one while Settings ▸
 *  Controllers is open. */
export async function midiListen(ports: string[] | null): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("midi_listen", { ports });
}

/** A note on or control change for the MIDI output named `port` (pad lights). */
export async function midiSend(port: string, bytes: number[]): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("midi_send", { port, bytes });
}

/** Export…: the save dialog, then the file written; its path, or null (closed). */
export async function controllersSave(text: string, name: string): Promise<string | null> {
  return invokeShell<string | null>("controllers_save", { text, name });
}
