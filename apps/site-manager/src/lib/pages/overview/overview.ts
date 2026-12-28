// Overview's "Needs attention" (plain TypeScript, unit tested): what waits for an admin or went
// wrong, in one line each, with the page that deals with it. Worst first.

import type { SetupView } from "@vesper/client/site";
import { plural } from "../../format";
import type { PageId } from "../../../shell/nav";

export interface OverviewFacts {
  setup: SetupView;
  /** Machines that need attention, and those out of reach. */
  needAttention: number;
  offline: number;
  joinRequests: number;
  /** Computers waiting to pair. */
  pairings: number;
  /** Computers whose updates need a look. */
  updates: number;
  failedRestores: number;
  /** The cloud copies: failing, late, or fine. */
  cloud: "error" | "warn" | null;
}

export interface AttentionItem {
  page: PageId;
  tone: "error" | "warn" | "info";
  text: string;
  /** The button's words. */
  open: string;
}

const RANK = { error: 0, warn: 1, info: 2 } as const;

export function attentionItems(f: OverviewFacts): AttentionItem[] {
  const out: AttentionItem[] = [];
  const add = (on: boolean | number, page: PageId, tone: AttentionItem["tone"], text: string, open: string) => {
    if (on) out.push({ page, tone, text, open });
  };
  add(f.setup === "wizard", "setup", "warn", "This site isn't set up yet.", "Set up");
  add(f.setup === "held", "setup", "info", "This site is being set up on another computer.", "Open Setup");
  add(f.needAttention, "devices", "warn", `${plural(f.needAttention, "device")} ${f.needAttention === 1 ? "needs" : "need"} attention.`, "Open Devices");
  add(f.offline, "devices", "error", `${plural(f.offline, "device")} ${f.offline === 1 ? "is" : "are"} offline.`, "Open Devices");
  add(f.pairings, "pcs", "info", `${plural(f.pairings, "PC")} ${f.pairings === 1 ? "is" : "are"} waiting to be approved.`, "Open PCs");
  add(f.joinRequests, "join", "info", `${plural(f.joinRequests, "device")} ${f.joinRequests === 1 ? "is" : "are"} asking to join.`, "Open Join requests");
  add(f.updates, "updates", "warn", `${plural(f.updates, "computer")} ${f.updates === 1 ? "needs" : "need"} a look in Updates.`, "Open Updates");
  add(f.failedRestores, "backups", "error", `${plural(f.failedRestores, "restore")} failed.`, "Open Backups");
  add(f.cloud === "error", "cloud", "error", "A cloud copy is failing.", "Open Cloud backup");
  add(f.cloud === "warn", "cloud", "warn", "A cloud copy is late.", "Open Cloud backup");
  return out.sort((a, b) => RANK[a.tone] - RANK[b.tone]);
}
