// The "Check Ready" check's findings (`POST /playlists/{id}/ready-check`) as its dialog
// shows them: in groups, problems first, with a headline. Plain functions, unit tested.

import type { ReadyCheck, ReadyFinding, ReadyPlace, ReadySeverity } from "$protocol";

export interface ReadyGroup {
  severity: ReadySeverity;
  title: string;
  findings: ReadyFinding[];
}

const GROUPS: { severity: ReadySeverity; title: string }[] = [
  { severity: "problem", title: "Problems" },
  { severity: "warning", title: "Worth a look" },
  { severity: "ok", title: "Fine" },
];

/** The findings by severity, worst first; empty groups left out. */
export function readyGroups(r: ReadyCheck): ReadyGroup[] {
  return GROUPS.map((g) => ({ ...g, findings: r.findings.filter((f) => f.severity === g.severity) })).filter((g) => g.findings.length);
}

/** The line on top, and how it is coloured. */
export function readyHeadline(r: ReadyCheck): { tone: ReadySeverity; title: string; detail: string } {
  const n = (s: ReadySeverity) => r.findings.filter((f) => f.severity === s).length;
  const [problems, warnings] = [n("problem"), n("warning")];
  const look = `${warnings} ${warnings === 1 ? "thing is" : "things are"} worth a look`;
  if (problems) {
    return {
      tone: "problem",
      title: problems === 1 ? "1 problem to fix" : `${problems} problems to fix`,
      detail: warnings ? `${look} too.` : "Everything else is fine.",
    };
  }
  if (warnings) return { tone: "warning", title: "Almost ready", detail: `No problems, but ${look}.` };
  return { tone: "ok", title: "Ready", detail: "Everything checked is fine." };
}

/** Where a finding is put right: a page of Oriel's (its button), or Vesper Site Manager's (said). */
export const PLACES: Record<ReadyPlace, { label: string; here: boolean }> = {
  screens: { label: "Screens", here: true },
  videoInputs: { label: "Video Inputs", here: true },
  displays: { label: "Displays", here: true },
  storage: { label: "Vesper Site Manager ▸ Codex", here: false },
  backups: { label: "Vesper Site Manager ▸ Backups", here: false },
  cloudBackup: { label: "Vesper Site Manager ▸ Cloud backup", here: false },
};
