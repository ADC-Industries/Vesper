// A Vesper server's services (`GET /server/services`: Screens, Cantor, Transept, Codex, Core), as
// Vesper Site Manager's Devices and the Launcher's Services tab show and switch them: the words
// and lights, the questions before one is turned off or restarted, and what a `409 liveShow`
// (somebody came in between) does. Plain TypeScript, unit tested; each app has its own look.

import type { ServerServices, ServiceStatus } from "$protocol";
import type { Tone } from "./site/words";

/** Where people turn a server's services on and off. */
export const SERVICES_PLACE = "Vesper Site Manager ▸ Devices ▸ Details ▸ Services";

/** How often an open list of services is read again (ms). */
export const SERVICES_POLL_MS = 3000;

/** How long a change may take: a running recording is finished and saved first (ms). */
export const SERVICE_CHANGE_MS = 120_000;

/** What may be done to a service. */
export type ServiceAct = "on" | "off" | "restart";

/** A service's light and word. */
export function serviceLight(s: Pick<ServiceStatus, "state" | "problem" | "restarts">): { status: Tone; text: string } {
  switch (s.state) {
    case "running":
      return { status: "ok", text: "Running" };
    case "starting":
      return { status: "warn", text: "Starting" };
    case "stopping":
      return { status: "off", text: "Stopping" };
    case "off":
      return { status: "off", text: "Off" };
    case "down":
      // It crashed and is started again; one that never ran can't start (`problem` says why).
      return { status: "error", text: s.problem && !s.restarts ? "Not running" : "Crashed, starting again" };
  }
}

/** What more there is to say about it: why it doesn't run, how often it stopped by itself. */
export function serviceNote(s: Pick<ServiceStatus, "problem" | "restarts">): string | null {
  if (s.problem) return s.problem;
  return s.restarts ? `Stopped by itself ${s.restarts === 1 ? "once" : `${s.restarts} times`} since the server started` : null;
}

/** The word shown while a change is under way. */
export const SERVICE_BUSY: Record<ServiceAct, string> = { on: "Turning on…", off: "Turning off…", restart: "Restarting…" };

/** "Turning off Cantor on Booth A". */
export function serviceActText(name: string, act: ServiceAct, server: string): string {
  return `${act === "restart" ? "Restarting" : act === "on" ? "Turning on" : "Turning off"} ${name} on ${server}`;
}

/** Restart is offered: the Codex's library is part of the core, and comes anew with that. */
export function canRestart(s: Pick<ServiceStatus, "id">): boolean {
  return s.id !== "codex";
}

/** One question before a service is turned off or restarted. Cancel is always the default. */
export interface ServiceQuestion {
  /** `free`: nobody uses it, the only question. `inUse`, then `last`: the two steps otherwise. */
  step: "free" | "inUse" | "last";
  title: string;
  text: string;
  /** Who and what uses it now (`inUse`). */
  uses: string[];
  /** The button that goes on. */
  confirm: string;
}

/** The questions before `act`, in order; `uses`: who and what uses the service now. */
export function serviceQuestions(s: Pick<ServiceStatus, "id" | "name" | "offMeans">, act: ServiceAct, server: string, uses: string[]): ServiceQuestion[] {
  if (act === "on") return [];
  const off = act === "off";
  const verb = off ? "Turn off" : "Restart";
  const many = s.id === "screens";
  const again = `${s.name} ${many ? "stop" : "stops"} for a few seconds and ${many ? "start" : "starts"} again.`;
  if (!uses.length) {
    const text = off ? `Nobody is using ${many ? "them" : "it"} now. ${s.offMeans}` : `Nobody is using ${many ? "them" : "it"} now. ${again}`;
    return [{ step: "free", title: `${verb} ${s.name} on ${server}?`, text, uses: [], confirm: verb }];
  }
  return [
    { step: "inUse", title: `${s.name} ${many ? "are" : "is"} in use on ${server}`, text: `Using ${many ? "them" : "it"} now:`, uses, confirm: `${verb} anyway` },
    {
      step: "last",
      title: `${verb} ${s.name} now?`,
      text: off ? `${s.offMeans} ${many ? "They stay" : "It stays"} off until someone turns ${many ? "them" : "it"} on again.` : `${again} ${s.offMeans}`,
      uses: [],
      confirm: `${verb} ${s.name}`,
    },
  ];
}

/** What the server answered: done; refused as it is in use (`live`: by whom); or null, it didn't
 *  happen and people know why (no password given, a notice shown). */
export type ServiceAnswer = { services: ServerServices } | { live: string[] } | null;

/** A `409 liveShow` as an answer (null: another refusal). */
export function liveAnswer(e: { code?: string | null; message: string; live?: string[] | null }): { live: string[] } | null {
  if (e.code !== "liveShow") return null;
  return { live: e.live?.length ? e.live : [e.message] };
}

/** A change sent to the server, as an answer; another refusal is thrown. */
export async function serviceAnswer(sent: Promise<ServerServices>): Promise<ServiceAnswer> {
  try {
    return { services: await sent };
  } catch (e) {
    const live = e instanceof Error ? liveAnswer(e) : null;
    if (live) return live;
    throw e;
  }
}

/**
 * Turns a service on or off, or restarts it: asks first (`serviceQuestions`), then sends it,
 * `confirm` once people said yes to one in use. Refused because somebody came in between: asked
 * from the first step again, with who that is. Null: cancelled, or it didn't happen.
 */
export async function changeService(
  s: Pick<ServiceStatus, "id" | "name" | "offMeans" | "uses">,
  act: ServiceAct,
  server: string,
  app: { ask: (q: ServiceQuestion) => Promise<boolean>; send: (confirm: boolean) => Promise<ServiceAnswer> },
): Promise<ServerServices | null> {
  let uses = act === "on" ? [] : s.uses.map((u) => u.text);
  for (;;) {
    for (const q of serviceQuestions(s, act, server, uses)) if (!(await app.ask(q))) return null;
    const r = await app.send(uses.length > 0);
    if (!r) return null;
    if ("services" in r) return r.services;
    if (act === "on") throw new Error(r.live.join(", "));
    uses = r.live;
  }
}

/** Core's restart: how often the server is asked (ms), how long one that keeps answering may
 *  have been away unseen, and when it counts as not coming back. */
const BACK = { every: 700, unseen: 15_000, gaveUp: 90_000 };

/**
 * Waits for a server whose Core restarts: it answers the change first, then is away for a few
 * seconds. `answers`: asks it (a failure counts as away). True: it is back; false: it isn't
 * after a minute and a half.
 */
export async function untilBack(
  answers: () => Promise<boolean>,
  clock: { now: () => number; wait: (ms: number) => Promise<void> } = { now: () => Date.now(), wait: (ms) => new Promise((r) => setTimeout(r, ms)) },
): Promise<boolean> {
  const from = clock.now();
  let away = false;
  for (;;) {
    await clock.wait(BACK.every);
    const here = await answers().catch(() => false);
    const passed = clock.now() - from;
    if (here && (away || passed > BACK.unseen)) return true;
    if (passed > BACK.gaveUp) return false;
    away ||= !here;
  }
}
