// Signage weather in Oriel (docs/SIGNAGE-PLAN.md): the built-in weather icons as SVG (the same
// shapes the server draws on the screens, crates/vesper-server/src/signage/icons.rs), the weather
// tokens slides take (the server's signage/tokens.rs), and the weather's status line.

import type { SignageWeatherStatus } from "$protocol";
import type { Status } from "../../ui/types";

type Box = [number, number, number, number];
type Prim =
  | { t: "ellipse"; b: Box; c: string }
  | { t: "star"; b: Box; points: number; inner: number; c: string }
  | { t: "bar"; b: Box; deg: number; c: string }
  | { t: "cloud"; b: Box; c: string }
  | { t: "moon"; b: Box; c: string }
  | { t: "bolt"; b: Box; c: string };

const SUN = "#fabd29";
const SUN_CORE = "#ffd95c";
const MOON = "#ede8c7";
const CLOUD = "#edf2fa";
const CLOUD_BACK = "#b3bdcf";
const STORM = "#949eb3";
const RAIN = "#5ca8ff";
const SNOW = "#dbf0ff";
const FOG = "#c2c9d9";

/** Every icon name the server gives. */
export const WEATHER_ICONS = ["clear", "clear-night", "partly-cloudy", "partly-cloudy-night", "cloudy", "fog", "drizzle", "rain", "freezing-rain", "snow", "thunderstorm"] as const;

function sun(x: number, y: number, s: number): Prim[] {
  const c = s * 0.26;
  return [
    { t: "star", b: [x, y, s, s], points: 12, inner: 0.74, c: SUN },
    { t: "ellipse", b: [x + c, y + c, s - 2 * c, s - 2 * c], c: SUN_CORE },
  ];
}

/** An icon's shapes in a unit square (empty: an unknown name). */
export function iconPrims(name: string): Prim[] {
  const front: Prim = { t: "cloud", b: [0.06, 0.36, 0.8, 0.48], c: CLOUD };
  const storm: Prim = { t: "cloud", b: [0.08, 0.06, 0.84, 0.5], c: STORM };
  const drop = (x: number, y: number): Prim => ({ t: "bar", b: [x, y, 0.06, 0.2], deg: 18, c: RAIN });
  const flake = (x: number, y: number): Prim => ({ t: "star", b: [x, y, 0.17, 0.17], points: 6, inner: 0.38, c: SNOW });
  switch (name) {
    case "clear":
      return sun(0.06, 0.06, 0.88);
    case "clear-night":
      return [{ t: "moon", b: [0.14, 0.1, 0.72, 0.8], c: MOON }];
    case "partly-cloudy":
      return [...sun(0.36, 0.04, 0.58), front];
    case "partly-cloudy-night":
      return [{ t: "moon", b: [0.44, 0.06, 0.44, 0.5], c: MOON }, front];
    case "cloudy":
      return [{ t: "cloud", b: [0.3, 0.14, 0.64, 0.4], c: CLOUD_BACK }, front];
    case "fog":
      return [
        { t: "cloud", b: [0.1, 0.06, 0.8, 0.48], c: CLOUD },
        { t: "bar", b: [0.1, 0.62, 0.8, 0.07], deg: 0, c: FOG },
        { t: "bar", b: [0.2, 0.74, 0.62, 0.07], deg: 0, c: FOG },
        { t: "bar", b: [0.1, 0.86, 0.8, 0.07], deg: 0, c: FOG },
      ];
    case "drizzle":
      return [
        storm,
        ...(
          [
            [0.27, 0.66],
            [0.47, 0.7],
            [0.67, 0.66],
            [0.37, 0.84],
            [0.57, 0.86],
          ] as const
        ).map(([x, y]): Prim => ({ t: "ellipse", b: [x, y, 0.07, 0.07], c: RAIN })),
      ];
    case "rain":
      return [storm, drop(0.28, 0.64), drop(0.48, 0.7), drop(0.68, 0.64)];
    case "freezing-rain":
      return [storm, drop(0.26, 0.64), flake(0.42, 0.7), drop(0.7, 0.64)];
    case "snow":
      return [{ t: "cloud", b: [0.08, 0.06, 0.84, 0.5], c: CLOUD }, flake(0.2, 0.64), flake(0.42, 0.76), flake(0.64, 0.64)];
    case "thunderstorm":
      return [storm, { t: "bolt", b: [0.36, 0.48, 0.3, 0.5], c: SUN }];
    default:
      return [];
  }
}

/** The crescent's outline in its unit box (as the server's `moon_points`). */
export function moonPoints(): [number, number][] {
  const pts: [number, number][] = [];
  for (let i = 0; i <= 16; i++) {
    const a = ((50 + (260 * i) / 16) * Math.PI) / 180;
    pts.push([Math.cos(a), -Math.sin(a)]);
  }
  const end = Math.atan2(0.766, 0.643 - 0.45);
  for (let i = 0; i <= 12; i++) {
    const a = -end - ((2 * Math.PI - 2 * end) * i) / 12;
    pts.push([0.45 + 0.79 * Math.cos(a), -(0.79 * Math.sin(a))]);
  }
  return pts.map(([x, y]) => [(x + 1) / 2, (y + 1) / 2]);
}

const BOLT: [number, number][] = [
  [0.55, 0],
  [0.08, 0.56],
  [0.44, 0.56],
  [0.28, 1],
  [0.92, 0.38],
  [0.54, 0.38],
  [0.78, 0],
];
const CLOUD_PARTS: [Box, Box, Box] = [
  [0.1, 0.22, 0.42, 0.62],
  [0.32, 0, 0.52, 0.78],
  [0, 0.46, 1, 0.54],
];

const n = (v: number) => String(Math.round(v * 1000) / 10);

function ellipse([x, y, w, h]: Box, c: string): string {
  return `<ellipse cx="${n(x + w / 2)}" cy="${n(y + h / 2)}" rx="${n(w / 2)}" ry="${n(h / 2)}" fill="${c}"/>`;
}
function polygon([x, y, w, h]: Box, pts: [number, number][], c: string): string {
  return `<polygon points="${pts.map(([px, py]) => `${n(x + px * w)},${n(y + py * h)}`).join(" ")}" fill="${c}"/>`;
}
function bar([x, y, w, h]: Box, deg: number, c: string): string {
  const r = n(Math.min(w, h) / 2);
  const rot = deg ? ` transform="rotate(${deg} ${n(x + w / 2)} ${n(y + h / 2)})"` : "";
  return `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" rx="${r}"${rot} fill="${c}"/>`;
}

/** An icon as SVG markup (a 100×100 view box; `""` for an unknown name). */
export function weatherIconSvg(name: string, size = 24): string {
  const prims = iconPrims(name);
  if (!prims.length) return "";
  const parts = prims.map((p) => {
    switch (p.t) {
      case "ellipse":
        return ellipse(p.b, p.c);
      case "star": {
        const k = p.points * 2;
        const pts: [number, number][] = [];
        for (let i = 0; i < k; i++) {
          const rad = i % 2 === 0 ? 0.5 : 0.5 * p.inner;
          const a = Math.PI * (i / p.points) - Math.PI / 2;
          pts.push([0.5 + rad * Math.cos(a), 0.5 + rad * Math.sin(a)]);
        }
        return polygon(p.b, pts, p.c);
      }
      case "bar":
        return bar(p.b, p.deg, p.c);
      case "cloud": {
        const [x, y, w, h] = p.b;
        const part = ([qx, qy, qw, qh]: Box): Box => [x + qx * w, y + qy * h, qw * w, qh * h];
        return ellipse(part(CLOUD_PARTS[0]), p.c) + ellipse(part(CLOUD_PARTS[1]), p.c) + bar(part(CLOUD_PARTS[2]), 0, p.c);
      }
      case "moon":
        return polygon(p.b, moonPoints(), p.c);
      case "bolt":
        return polygon(p.b, BOLT, p.c);
    }
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="${size}" height="${size}" aria-hidden="true">${parts.join("")}</svg>`;
}

/** The weather tokens slides take (the server's `signage::tokens::TOKENS`). */
export const WEATHER_TOKENS: { token: string; label: string }[] = [
  { token: "weather.place", label: "Place" },
  { token: "weather.temp", label: "Temperature now" },
  { token: "weather.text", label: "Sky now (Light rain)" },
  { token: "weather.high", label: "Today's high" },
  { token: "weather.low", label: "Today's low" },
  { token: "weather.rain", label: "Today's chance of rain" },
  { token: "weather.icon", label: "Icon now (alone in its box)" },
  { token: "weather.unit", label: "Unit (F or C)" },
  { token: "weather.credit", label: "Credit (Open-Meteo.com)" },
  { token: "weather.updated", label: "Read at (10:42)" },
  { token: "weather.tomorrow.day", label: "Tomorrow's weekday" },
  { token: "weather.tomorrow.text", label: "Tomorrow's sky" },
  { token: "weather.tomorrow.high", label: "Tomorrow's high" },
  { token: "weather.tomorrow.low", label: "Tomorrow's low" },
  { token: "weather.tomorrow.rain", label: "Tomorrow's chance of rain" },
  { token: "weather.tomorrow.icon", label: "Tomorrow's icon (alone in its box)" },
  { token: "weather.tomorrow.date", label: "Tomorrow's date" },
];

/** The weather's status line: off, its last read, or why reads fail (the last forecast kept). */
export function weatherStatus(on: boolean, placed: boolean, st: SignageWeatherStatus | undefined, now: number): { status: Status; label: string } {
  if (!on) return { status: "off", label: "Weather is off" };
  if (!placed) return { status: "off", label: "No place set" };
  const ago = (t: number) => {
    const min = Math.max(0, Math.round((now - t) / 60000));
    if (min === 0) return "just now";
    if (min < 120) return `${min} min ago`;
    return `${Math.round(min / 60)} h ago`;
  };
  const read = st?.readAt;
  if (st?.problem) {
    if (read !== undefined && read !== null) return { status: "warn", label: `Kept the forecast read ${ago(read)}: ${st.problem}` };
    return { status: "error", label: st.problem };
  }
  if (read === undefined || read === null) return { status: "off", label: "Not read yet" };
  return { status: "ok", label: `Updated ${ago(read)}` };
}
