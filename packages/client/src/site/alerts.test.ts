import { describe, expect, it } from "vitest";
import type { AcknowledgedAlert, QueuedRestore } from "$protocol";
import { acknowledgedLines, cloudKey, faultKey, installKey, isOpen, offlineKey, problemKey, restoreAlerts, restoreKey, stoppedKey, updateKey } from "./alerts";

const AT = "2026-12-30T09:00:00Z";

describe("an alert's key", () => {
  // The same examples as in crates/protocol/src/alerts.rs: the server drops and counts by them.
  it("is written as the server writes it", () => {
    const fault = { key: "Sound desk:error:crashed" };
    expect([
      faultKey("fp-chapel", fault),
      faultKey(null, fault),
      problemKey("fp-lobby", { key: "clock_unlocked:warning" }),
      offlineKey("fp-lobby", AT),
      stoppedKey("m-1", "cantor"),
      updateKey("m-1", "oriel", AT),
      installKey("m-1", "oriel", AT),
      restoreKey("r-7"),
      cloudKey("", "library", "failing"),
      cloudKey("fp-chapel", "recordings", "late"),
    ]).toEqual([
      "fault:fp-chapel:Sound desk:error:crashed",
      "fault:self:Sound desk:error:crashed",
      "problem:fp-lobby:clock_unlocked:warning",
      "offline:fp-lobby:2026-12-30T09:00:00Z",
      "stopped:m-1:cantor",
      "update:m-1:oriel:2026-12-30T09:00:00Z",
      "install:m-1:oriel:2026-12-30T09:00:00Z",
      "restore:r-7",
      "cloud:self/library:failing",
      "cloud:fp-chapel/recordings:late",
    ]);
  });
});

describe("what is acknowledged", () => {
  it("is open until all of it is", () => {
    const a = { key: "a", also: ["b"] };
    expect(isOpen(a, new Set())).toBe(true);
    expect(isOpen(a, new Set(["a"]))).toBe(true);
    expect(isOpen(a, new Set(["a", "b"]))).toBe(false);
  });
  it("is one line where two sources said the same", () => {
    const ack = (key: string, machine: string, text = "The clock isn't locked."): AcknowledgedAlert => ({ key, text, machine, by: "Booth", at: AT });
    expect(acknowledgedLines([ack("a", "Chapel Box"), ack("b", "Chapel Box"), ack("c", "Lobby")])).toEqual([
      { keys: ["a", "b"], text: "The clock isn't locked.", machine: "Chapel Box", by: "Booth", at: AT },
      { keys: ["c"], text: "The clock isn't locked.", machine: "Lobby", by: "Booth", at: AT },
    ]);
  });
  it("can be a restore that failed, not one that runs", () => {
    const r = (id: string, state: QueuedRestore["state"], error?: string) => ({ id, state, error, targetName: "Booth A" }) as QueuedRestore;
    expect(restoreAlerts([r("1", "failed", "disk full"), r("2", "applying"), r("3", "failed")])).toEqual([
      { key: "restore:1", text: "A restore failed: disk full", machine: "Booth A" },
      { key: "restore:3", text: "A restore failed.", machine: "Booth A" },
    ]);
  });
});
