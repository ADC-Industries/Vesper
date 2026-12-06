// Settings ▸ Audio ▸ Audio inputs: which channels of the device an input takes, as the input's
// channel routes (source channel → bus channel; the bus is stereo): a stereo pair (channel N
// left, N + 1 right) or one channel on both sides. Keys: `stereo:N`, `mono:N` (N 0-based).

import type { AudioInputDeviceState, AudioInputMode, ChannelRoute } from "$protocol";

/** The routes of a channel choice. */
export function routesFor(key: string): ChannelRoute[] {
  const [kind, n] = key.split(":");
  const c = Math.max(0, Math.floor(Number(n) || 0));
  return kind === "mono"
    ? [
        { source: c, dest: 0 },
        { source: c, dest: 1 },
      ]
    : [
        { source: c, dest: 0 },
        { source: c + 1, dest: 1 },
      ];
}

/** The channel choice of an input's routes (`custom` for routes made elsewhere). */
export function channelKey(routes: ChannelRoute[] | undefined): string {
  const r = (routes ?? []).filter((x) => !x.muted);
  if (!r.length) return "stereo:0";
  const l = r.find((x) => (x.dest ?? 0) === 0);
  const rt = r.find((x) => x.dest === 1);
  if (r.length !== 2 || !l || !rt) return "custom";
  const a = l.source ?? 0;
  const b = rt.source ?? 0;
  if (a === b) return `mono:${a}`;
  if (b === a + 1) return `stereo:${a}`;
  return "custom";
}

/** The channel choices of a device with `count` channels (2 when not known), mono first.
 *  `current` is kept when it lies beyond them. */
export function channelOptions(count: number | null | undefined, current: string): { value: string; label: string }[] {
  const n = Math.max(1, Math.min(32, count || 2));
  const out: { value: string; label: string }[] = [];
  for (let i = 0; i < n; i++) out.push({ value: `mono:${i}`, label: `${i + 1} (mono)` });
  for (let i = 0; i + 1 < n; i += 2) out.push({ value: `stereo:${i}`, label: `${i + 1} + ${i + 2} (stereo)` });
  if (!out.some((o) => o.value === current)) {
    const [kind, c] = current.split(":");
    const i = Number(c) || 0;
    out.push({ value: current, label: kind === "mono" ? `${i + 1} (mono)` : kind === "stereo" ? `${i + 1} + ${i + 2} (stereo)` : "Custom routing" });
  }
  return out;
}

/** The device line of an input, for people. */
export function deviceStatus(state: AudioInputDeviceState | undefined, detail: string | null | undefined): { cls: "ok" | "bad" | "off"; text: string } {
  switch (state) {
    case "running":
      return { cls: "ok", text: "Running" };
    case "failing":
      return { cls: "bad", text: `Breaking up${detail ? `: ${detail}` : ""}` };
    case "missing":
      return { cls: "bad", text: `Not available${detail ? `: ${detail}` : ""} (tried again every few seconds)` };
    case "starting":
      return { cls: "off", text: "Opening…" };
    default:
      return { cls: "off", text: "No device chosen" };
  }
}

/** The mode choices of an input: Off (only actions and the button turn it on) and On (on when
 *  the server starts and when set to On). The Auto modes (tied to video inputs, from an
 *  imported library) are kept but not supported yet: listed, not offered. */
export function modeOptions(current: AudioInputMode | undefined): { value: AudioInputMode; label: string; disabled?: boolean }[] {
  const out: { value: AudioInputMode; label: string; disabled?: boolean }[] = [
    { value: "off", label: "Off" },
    { value: "on", label: "On (starts with the server)" },
  ];
  if (current === "autoOn" || current === "autoOff" || current === "unknown") out.push({ value: current, label: "Auto (not supported yet)", disabled: true });
  return out;
}
