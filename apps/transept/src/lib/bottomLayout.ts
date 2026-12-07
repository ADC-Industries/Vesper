// The Switcher's bottom row: the stream mix strip's width, set with the divider between it
// and the cameras / Stream & record panels and kept per PC. The strip never gets narrower than
// the master and two channels, and the cameras panel keeps room for its pan pad and presets.

/** The strip's least width (px): two channels and the master. */
export const MIX_MIN = 260;
/** The cameras panel's least width (px). */
export const CAMERAS_MIN = 380;

/** The strip's width (px) within the row: at least {@link MIX_MIN}, leaving the cameras
 *  {@link CAMERAS_MIN} and Stream & record its own width. */
export function clampMix(width: number, row: number, stream: number): number {
  const max = Math.max(MIX_MIN, row - CAMERAS_MIN - stream - 1);
  return Math.round(Math.min(max, Math.max(MIX_MIN, width)));
}

/** The width kept for this PC (null: the default layout). */
export function storedMix(raw: string | null): number | null {
  if (raw === null || raw === "") return null;
  const v = Number(raw);
  return Number.isFinite(v) && v > 0 ? Math.round(v) : null;
}
