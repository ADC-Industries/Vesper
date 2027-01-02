// Acknowledged alerts (`/site/alerts/acknowledged`): the key that names an alert and its
// occurrence, and the "Acknowledged" list. The server makes the same keys
// (crates/protocol/src/alerts.rs, which says what makes one occurrence); the tests of both hold
// the same examples. Plain TypeScript.

import type { AcknowledgedAlert, DeviceProblem, MachineFault, QueuedRestore } from "$protocol";

/** Stands for the server asked in a key while its machine has no fingerprint, and for its own cloud copies. */
const THIS_SERVER = "self";

/** A fault of a Vesper server (null: the server asked, without a fingerprint). */
export const faultKey = (server: string | null, f: Pick<MachineFault, "key">) => `fault:${server ?? THIS_SERVER}:${f.key}`;
export const problemKey = (fingerprint: string, p: Pick<DeviceProblem, "key">) => `problem:${fingerprint}:${p.key}`;
export const offlineKey = (fingerprint: string, lastSeen: string | undefined) => `offline:${fingerprint}:${lastSeen ?? ""}`;
export const stoppedKey = (machineId: string, product: string) => `stopped:${machineId}:${product}`;
export const updateKey = (machineId: string, product: string, at: string) => `update:${machineId}:${product}:${at}`;
export const installKey = (machineId: string, product: string, at: string) => `install:${machineId}:${product}:${at}`;
export const restoreKey = (id: string) => `restore:${id}`;
/** A machine's cloud copy (`fingerprint`: empty for this server). */
export const cloudKey = (fingerprint: string, job: string, how: "failing" | "late") => `cloud:${fingerprint || THIS_SERVER}/${job}:${how}`;

/** An alert that can be acknowledged. */
export interface Alert {
  key: string;
  /** Other keys of the same thing (told by two sources): acknowledged with it. */
  also?: string[];
  text: string;
  /** The machine it is about, by name. */
  machine?: string;
}

/** The keys of what is acknowledged. */
export type Acked = ReadonlySet<string>;
export const NONE_ACKED: Acked = new Set();

export const keysOf = (a: Pick<Alert, "key" | "also">): string[] => [a.key, ...(a.also ?? [])];
/** Nobody acknowledged it (all of it). */
export const isOpen = (a: Pick<Alert, "key" | "also">, acked: Acked): boolean => keysOf(a).some((k) => !acked.has(k));

/** The restores that failed. */
export function restoreAlerts(restores: QueuedRestore[]): Alert[] {
  return restores.filter((r) => r.state === "failed").map((r) => ({ key: restoreKey(r.id), text: `A restore failed${r.error ? `: ${r.error}` : "."}`, machine: r.targetName }));
}

/** A line of the "Acknowledged" list. */
export interface AcknowledgedLine {
  keys: string[];
  text: string;
  machine?: string;
  by: string;
  at: string;
}

/** The "Acknowledged" list, as the server sends it (the newest first): what was told by two
 *  sources is one line, and is undone as one. */
export function acknowledgedLines(list: AcknowledgedAlert[]): AcknowledgedLine[] {
  const out: AcknowledgedLine[] = [];
  for (const { key, ...a } of list) {
    const same = out.find((l) => l.text === a.text && l.machine === a.machine);
    if (same) same.keys.push(key);
    else out.push({ keys: [key], ...a });
  }
  return out;
}
