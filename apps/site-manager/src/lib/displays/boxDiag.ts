// A Vesper Mosaic Display box's diagnostics under Devices
// (`GET /mosaic/boxes/{machine}/diagnostics`, plan §8): each check's tone, the section's state
// in words, the wait for IDN's network checks on the box, and errors in plain words.
import type { DiagMark, DiagReport, DiagSection, IdnDoctorReport } from "$protocol";
import type { IdnTone as Tone } from "@vesper/ui";

/** A check's or a section's tone (the Diagnostics dialog's). */
export function markTone(m: DiagMark): Tone {
  return m === "fail" ? "error" : m === "warn" ? "warn" : m === "skipped" ? "skip" : "ok";
}

/** A section's state in words. */
export function sectionState(s: DiagSection): string {
  const count = (m: DiagMark) => s.checks.filter((c) => c.mark === m).length;
  switch (s.mark) {
    case "fail": {
      const n = count("fail");
      return n === 1 ? "1 problem" : `${n} problems`;
    }
    case "warn": {
      const n = count("warn");
      return n === 1 ? "1 thing worth checking" : `${n} things worth checking`;
    }
    case "skipped":
      return "Not checked";
    default:
      return "All fine";
  }
}

/** Why a box's diagnostics couldn't be had, in plain words. */
export function boxDiagError(e: unknown): string {
  const status = (e as { status?: number } | null)?.status;
  if (status === 403) return "Only operators and admins can see a display machine's diagnostics.";
  if (status === 404) return "This server can't fetch a display machine's diagnostics (update it), or the machine isn't in the site now.";
  if (status === 409) return "Only a machine with Vesper Mosaic Display reports its diagnostics.";
  const msg = e instanceof Error ? e.message : String(e);
  return status === 503 ? `The machine didn't answer: ${msg}` : msg;
}

/** Fetches the report until IDN's checks on the box have a result that isn't pending (they
 * take a few seconds), calling `seen` with each report; at most `tries` times, `wait(i)` ms
 * apart. Gives the last IDN report it saw (an older one) when the checks never finish. */
export async function untilIdn(
  fetch: () => Promise<DiagReport>,
  seen: (r: DiagReport) => void,
  tries = 20,
  wait: (i: number) => number = (i) => (i === 0 ? 500 : 1500),
): Promise<IdnDoctorReport> {
  let last: IdnDoctorReport | undefined;
  for (let i = 0; i < tries; i++) {
    const r = await fetch();
    seen(r);
    if (r.idn) last = r.idn;
    if (r.idn && !r.idnPending) return r.idn;
    await new Promise((ok) => setTimeout(ok, wait(i)));
  }
  if (last) return last;
  throw new Error("The machine's network checks didn't finish.");
}
