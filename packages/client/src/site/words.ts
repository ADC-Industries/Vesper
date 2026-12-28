// Words and small facts about a site that more than one Vesper app needs: times for people, the
// admin password's least length, and whether the site is set up. Plain TypeScript, unit tested
// with Vesper Site Manager's pages.

import type { SiteSetupState } from "$protocol";

/** A state's colour (the same names as `@vesper/ui`'s StatusDot). */
export type Tone = "ok" | "off" | "warn" | "error" | "info";

/** The admin password's least length (`protocol::ADMIN_PASSWORD_MIN_CHARS`). */
export const ADMIN_PASSWORD_MIN = 8;

/** "Today 06:00", "Yesterday 02:00", "Fri 21 Nov 02:00" (local time), "–" for nothing. */
export function formatWhen(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "–";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "–";
  const d = new Date(t);
  const time = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(new Date(now)) - day(d)) / 86_400_000);
  if (diff === 0) return `Today ${time}`;
  if (diff === 1) return `Yesterday ${time}`;
  if (diff === -1) return `Tomorrow ${time}`;
  const year = d.getFullYear() !== new Date(now).getFullYear() ? { year: "numeric" as const } : {};
  return `${d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", ...year })} ${time}`;
}

/** "2 min ago", "3 h ago", "4 days ago". */
export function ago(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  const s = Math.max(0, Math.round((now - t) / 1000));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86_400) return `${Math.floor(s / 3600)} h ago`;
  const d = Math.floor(s / 86_400);
  return `${d} day${d === 1 ? "" : "s"} ago`;
}

/** What the setup shows this window: nothing (set up, or unknown), the wizard (it holds the
 *  setup) or who holds it. */
export type SetupView = "none" | "wizard" | "held";

export function setupView(setup: SiteSetupState | null | undefined): SetupView {
  if (!setup || setup.setUp) return "none";
  return setup.youHold ? "wizard" : "held";
}
