// What the apps' shots.mjs scripts share (Oriel's, Transept's, Cantor's): the run split into jobs
// side by side, and which pictures are kept.
//
// - `splitRun` starts one Node process per job (its own browser and stub server, so no job sees
//   another's state) and passes their output on line by line. It returns only inside a job.
// - SHOTS_PICTURES=failed: every step runs as usual, but only a failed step's picture is kept
//   (`<w>-failed-<step>.png`). Without it every picture is written.
// - SHOTS_JOBS: how many jobs run at once (each app has its own default).
// - A failed step prints a "shots: " line (the checks count them) and the run goes on. A job that
//   stops early prints one too, and the run ends with exit code 1.

import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const FAILED_ONLY = process.env.SHOTS_PICTURES === "failed";

/**
 * In the process the user started: `build()`, then every job in its own process, then exit.
 * In a job's process: returns that job.
 * @param {{ script: string, out: string, jobs: string[], atOnce: number, build: () => void }} o
 * @returns {Promise<string>}
 */
export async function splitRun({ script, out, jobs, atOnce, build }) {
  if (process.env.SHOTS_JOB) return process.env.SHOTS_JOB;
  build();
  mkdirSync(out, { recursive: true });
  const t0 = Date.now();
  const total = { taken: 0, saved: 0 };
  const times = [];
  let stopped = 0;
  const queue = [...jobs];
  const runOne = (job) =>
    new Promise((done) => {
      const child = spawn(process.execPath, [fileURLToPath(script), out], {
        env: { ...process.env, SHOTS_JOB: job },
        stdio: ["ignore", "pipe", "pipe", "ipc"],
      });
      const started = Date.now();
      let result = null;
      child.on("message", (m) => (result = m));
      // (whole lines, so two jobs' lines never mix)
      createInterface({ input: child.stdout }).on("line", (l) => console.log(l));
      createInterface({ input: child.stderr }).on("line", (l) => console.error(l));
      child.on("close", (code, signal) => {
        if (code !== 0 || !result) {
          stopped++;
          console.warn(`shots: ${job}: the job stopped early (${signal ?? `exit ${code}`})`);
        }
        total.taken += result?.taken ?? 0;
        total.saved += result?.saved ?? 0;
        times.push([Math.round((Date.now() - started) / 1000), job]);
        done();
      });
    });
  const limit = Math.max(1, Number(process.env.SHOTS_JOBS) || atOnce);
  await Promise.all(
    Array.from({ length: Math.min(limit, queue.length) }, async () => {
      while (queue.length) await runOne(queue.shift());
    }),
  );
  const secs = Math.round((Date.now() - t0) / 1000);
  console.log(`${total.taken} shots, ${total.saved} pictures saved in ${out} (${secs} s)`);
  // (what to split further when a run gets long)
  const [slow] = times.sort((a, b) => b[0] - a[0]);
  if (slow) console.log(`the longest job: ${slow[0]} s, ${slow[1]}`);
  process.exit(stopped ? 1 : 0);
}

/**
 * `page.screenshot`, tried again when the browser itself couldn't take the picture (seen right
 * after its start, with many browsers starting at once). Anything else fails as usual.
 */
export async function capture(page, options) {
  for (let left = 3; ; left--) {
    try {
      return await page.screenshot(options);
    } catch (e) {
      if (left === 0 || !/Unable to capture screenshot/.test(e.message)) throw e;
      await new Promise((r) => setTimeout(r, 500));
    }
  }
}

/**
 * A job's pictures and steps.
 * `watch(page)`: the page a failed step's picture is taken of.
 */
export function picturesOf(out, w) {
  let watched = null;
  let taken = 0;
  let saved = 0;
  const save = async (page, name) => {
    await capture(page, { path: join(out, `${w}-${name}.png`) });
    saved++;
  };
  return {
    watch: (page) => (watched = page),
    async shot(page, name) {
      // (without a picture, still let the page draw what the step did)
      if (FAILED_ONLY) await page.evaluate(() => new Promise((r) => (requestAnimationFrame(() => requestAnimationFrame(r)), setTimeout(r, 500))));
      else await save(page, name);
      taken++;
    },
    /** Runs a step; a selector that moved in a redesign prints a line instead of stopping. */
    async step(label, fn) {
      try {
        await fn();
      } catch (e) {
        // The first line, and which element Playwright was waiting for.
        const lines = String(e?.message ?? e).split("\n");
        const what = lines.find((l) => l.includes("waiting for"))?.trim();
        const name = `failed-${label.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-|-$/g, "")}`;
        const pic = watched && (await save(watched, name).then(() => true, () => false));
        console.warn(`shots: [${w}] ${label}: ${lines[0]}${what ? ` (${what})` : ""}${pic ? ` [${w}-${name}.png]` : ""}`);
      }
    },
    /** The job is done: its counts go to `splitRun`. */
    finish: () => new Promise((r) => (process.send ? process.send({ taken, saved }, () => (process.disconnect(), r())) : r())),
  };
}
