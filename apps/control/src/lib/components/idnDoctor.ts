// IDN's network checks on the server's machine (`GET /api/v1/diagnostics/idn`) in the
// Diagnostics dialog: each group's tone and words, which groups start open (those with
// something to look at; the server already puts problems first), and errors in plain words.
import type { IdnCheckStatus, IdnDoctorGroup, IdnDoctorReport } from "$protocol";

export type Tone = "ok" | "warn" | "error" | "skip";

/** A check's or a group's tone. */
export function tone(s: IdnCheckStatus): Tone {
  return s === "failed" ? "error" : s === "warning" ? "warn" : s === "skipped" ? "skip" : "ok";
}

/** A group's state in words. */
export function groupState(g: IdnDoctorGroup): string {
  const count = (s: IdnCheckStatus) => g.checks.filter((c) => c.status === s).length;
  switch (g.status) {
    case "failed": {
      const n = count("failed");
      return n === 1 ? "1 problem" : `${n} problems`;
    }
    case "warning": {
      const n = count("warning");
      return n === 1 ? "1 thing worth checking" : `${n} things worth checking`;
    }
    case "skipped":
      return "Not checked";
    default:
      return "All fine";
  }
}

/** Groups with a problem or something worth checking start open; fine ones collapsed. */
export function startsOpen(g: IdnDoctorGroup): boolean {
  return g.status === "failed" || g.status === "warning";
}

/** The line under the headline: counts and how long the checks took. */
export function summary(r: IdnDoctorReport): string {
  if (!r.ran) return r.problem ?? "The checks couldn't run.";
  const p = r.problems === 1 ? "1 problem" : `${r.problems} problems`;
  return `${p}, ${r.warnings} worth checking · checked in ${(r.durationMs / 1000).toFixed(1)} s`;
}

/** Why the checks couldn't be asked for, in plain words. */
export function errorText(e: unknown): string {
  const status = (e as { status?: number } | null)?.status;
  if (status === 403) return "Only operators and admins can run the network checks.";
  if (status === 404) return "This server doesn't have IDN's network checks yet (update it).";
  return e instanceof Error ? e.message : String(e);
}
