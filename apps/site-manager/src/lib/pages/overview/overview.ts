// Overview's "Needs attention" (plain TypeScript, unit tested): what waits for an admin or went
// wrong, in one line each, with the page that deals with it. Worst first.

import type { SetupView } from "@vesper/client/site";
import { plural } from "../../format";
import type { Covered } from "../site/faults";
import type { PageId } from "../../../shell/nav";

export interface OverviewFacts {
  setup: SetupView;
  /** Machines that need attention, and those out of reach. */
  needAttention: number;
  offline: number;
  /** Machines something doesn't work on (`brokenMachines`), not counted in the others. */
  broken: { key: string; name: string; problems: number }[];
  /** The server's own services that crashed or don't run. */
  crashed: number;
  /** Devices waiting to be let in. */
  waiting: number;
  failedRestores: number;
  /** The cloud copies: failing, late, or fine. */
  cloud: "error" | "warn" | null;
  /** What the Acknowledge button of a line covers (a broken machine's: by its key). What waits
   *  for an admin has none. */
  covers?: { needAttention?: Covered; offline?: Covered; restores?: Covered; cloud?: Covered; broken?: Record<string, Covered> };
}

export interface AttentionItem {
  page: PageId;
  tone: "error" | "warn" | "info";
  text: string;
  /** The button's words. */
  open: string;
  /** The machine it is about, opened there (its `Machine.key`). */
  machine?: string;
  /** What its Acknowledge button acknowledges; absent: it has none. */
  covers?: Covered;
}

const RANK = { error: 0, warn: 1, info: 2 } as const;

export function attentionItems(f: OverviewFacts): AttentionItem[] {
  const out: AttentionItem[] = [];
  const add = (on: boolean | number, page: PageId, tone: AttentionItem["tone"], text: string, open: string, covers?: Covered) => {
    if (on) out.push({ page, tone, text, open, covers });
  };
  const c: NonNullable<OverviewFacts["covers"]> = f.covers ?? {};
  add(f.setup === "wizard", "setup", "warn", "This site isn't set up yet.", "Set up");
  add(f.setup === "held", "setup", "info", "This site is being set up on another computer.", "Open Setup");
  add(f.crashed, "logs", "error", `${plural(f.crashed, "service")} on this server ${f.crashed === 1 ? "isn't" : "aren't"} running.`, "Open Logs");
  for (const m of f.broken) out.push({ page: "devices", tone: "error", text: `${m.name} has ${plural(m.problems, "problem")}.`, open: "Open Devices", machine: m.key, covers: c.broken?.[m.key] });
  add(f.needAttention, "devices", "warn", `${plural(f.needAttention, "device")} ${f.needAttention === 1 ? "needs" : "need"} attention.`, "Open Devices", c.needAttention);
  add(f.offline, "devices", "error", `${plural(f.offline, "device")} ${f.offline === 1 ? "is" : "are"} offline.`, "Open Devices", c.offline);
  add(f.waiting, "devices", "info", `${plural(f.waiting, "device")} ${f.waiting === 1 ? "is" : "are"} waiting to be let in.`, "Open Devices");
  add(f.failedRestores, "backups", "error", `${plural(f.failedRestores, "restore")} failed.`, "Open Backups", c.restores);
  add(f.cloud === "error", "cloud", "error", "A cloud copy is failing.", "Open Cloud backup", c.cloud);
  add(f.cloud === "warn", "cloud", "warn", "A cloud copy is late.", "Open Cloud backup", c.cloud);
  return out.sort((a, b) => RANK[a.tone] - RANK[b.tone]);
}

/** The title of a line's Acknowledge button. */
export const acknowledgeTitle = ({ alerts, servers }: Covered): string =>
  alerts.length > 1 || servers.length ? "Acknowledges everything this line counts, until it happens again or gets worse" : "It leaves the counts until it happens again or gets worse";
