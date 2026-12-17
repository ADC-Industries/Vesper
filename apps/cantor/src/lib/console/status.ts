// The footer's console items (CantorConsoleB): where the inputs come from and the in-ears.
// Pure (unit tested).

import type { DeskView } from "./desk";

/** "Stage box A · Stage box B · Vesper": the machines the desk's inputs come from (null: none). */
export function sourcesLine(d: Pick<DeskView, "sources"> | null): string | null {
  return d && d.sources.length ? d.sources.join(" · ") : null;
}

/** "In-ears: 22 channels · 3 phones listening" (null while no channel is in the flow). */
export function iemLine(d: Pick<DeskView, "iem"> | null): string | null {
  if (!d || !d.iem.channels) return null;
  const ch = `${d.iem.channels} channel${d.iem.channels === 1 ? "" : "s"}`;
  const ph = d.iem.phones ? `${d.iem.phones} phone${d.iem.phones === 1 ? "" : "s"} listening` : "no phones listening";
  return `In-ears: ${ch} · ${ph}`;
}
