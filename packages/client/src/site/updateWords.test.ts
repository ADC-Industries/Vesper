import { describe, expect, it } from "vitest";
import type { LauncherEntry, LauncherProduct } from "$protocol";
import { addVersion, attentionCount, broughtIn, byProduct, bytes, githubLine, packageSource, productName, queuedAdds, roleLabel, canAct, healthLine, launcherAlerts, outcomeText, pendingFor, platformLabel, seenAgo, sourcesText, stateLabel, stateTone, updateFor, waitingText } from "./updateWords";

/** The installs that failed, among what is wrong. */
const failedAdds = (e: Parameters<typeof launcherAlerts>[0]) => launcherAlerts(e).filter((a) => a.key.startsWith("install:"));

const product = (p: Partial<LauncherProduct> = {}): LauncherProduct => ({ product: "vesper", name: "Vesper", version: "0.1.0", state: "running", restarts: 0, ...p });
const entry = (e: Partial<LauncherEntry> = {}, p: Partial<LauncherProduct> = {}): LauncherEntry => ({
  report: { machineId: "m1", machineName: "Booth A", launcherVersion: "0.1.0", platform: "linux-x86_64", roles: [], products: [product(p)], health: { cpus: 8, gpus: [] } },
  lastSeenSeconds: 3,
  online: true,
  pending: [],
  updates: [],
  ...e,
});

describe("Updates words", () => {
  it("names states and outcomes", () => {
    expect(stateLabel("rollingBack")).toBe("Rolling back");
    expect(stateTone("running")).toBe("ok");
    expect(stateTone("updating")).toBe("warn");
    expect(stateTone("failed")).toBe("error");
    // An app the Launcher installs but doesn't run (Oriel): calm, never an error.
    expect(stateLabel("installed")).toBe("Installed");
    expect(stateTone("installed")).toBe("off");
    expect(outcomeText({ from: "0.1.0", to: "0.2.0", result: "installed", message: "", at: "" })).toBe("Updated 0.1.0 → 0.2.0");
    expect(outcomeText({ from: "0.1.0", to: "0.2.0", result: "rolledBack", message: "x", at: "" })).toBe("0.2.0 didn't come up healthy: back on 0.1.0");
    expect(outcomeText({ from: "0.2.0", to: "0.1.0", result: "installed", message: "rolled back by hand", at: "" })).toBe("Rolled back 0.2.0 → 0.1.0");
    expect(outcomeText({ to: "0.2.0", result: "failed", message: "bad signature", at: "" })).toBe("0.2.0 failed: bad signature");
    // A newer Launcher's state or outcome this version doesn't know.
    expect(stateLabel("unknown")).toBe("Unknown state");
    expect(stateTone("unknown")).toBe("off");
    expect(outcomeText({ to: "0.2.0", result: "unknown", message: "", at: "" })).toBe("0.2.0: unknown outcome");
    expect(pendingFor(entry({ pending: [{ type: "unknown" }] }), "vesper")).toBeNull();
  });

  it("says an app's update waits until the app is closed on its PC, and lets it be started again", () => {
    const waiting = { to: "0.5.8", since: "2026-12-18T10:00:00Z", later: false, closing: false, asking: false };
    const e = entry({ updates: [{ product: "vesper-oriel", version: "0.5.8", package: "p1" }] }, { product: "vesper-oriel", name: "Vesper Oriel", state: "needsClose", waiting });
    const p = e.report.products[0]!;
    expect(stateLabel("needsClose")).toBe("Waiting to update");
    expect(stateTone("needsClose")).toBe("warn");
    expect(waitingText(e, p)).toBe("0.5.8: Vesper Oriel is open on Booth A. Close it to update.");
    expect(waitingText(e, { ...p, waiting: { ...waiting, later: true } })).toBe("0.5.8: Vesper Oriel is open on Booth A. Close it to update. (Later was chosen there.)");
    expect(waitingText(e, { ...p, waiting: { ...waiting, closing: true } })).toBe("0.5.8: closing Vesper Oriel on Booth A to update");
    expect(waitingText(e, product())).toBeNull();
    // Update again asks on the PC again.
    expect(canAct(e, p)).toBe(true);
  });

  it("finds updates and queued actions; acts only when it can", () => {
    const e = entry({ updates: [{ product: "vesper", version: "0.2.0", package: "p1" }] });
    expect(updateFor(e, "vesper")).toBe("0.2.0");
    expect(updateFor(e, "oriel")).toBeNull();
    expect(canAct(e, e.report.products[0]!)).toBe(true);
    const queued = entry({ pending: [{ type: "update", product: "vesper", version: "0.2.0" }] });
    expect(pendingFor(queued, "vesper")).toBe("Update to 0.2.0 queued: its Launcher takes it within 30 seconds");
    expect(canAct(queued, queued.report.products[0]!)).toBe(false);
    expect(pendingFor(entry({ pending: [{ type: "rollback", product: "vesper" }] }), "vesper")).toBe("Roll back queued: its Launcher takes it within 30 seconds");
    const offline = entry({ online: false });
    expect(canAct(offline, offline.report.products[0]!)).toBe(false);
    const busy = entry({}, { state: "updating" });
    expect(canAct(busy, busy.report.products[0]!)).toBe(false);
  });

  it("counts machines needing attention", () => {
    expect(attentionCount([entry(), entry({ online: false }), entry({}, { state: "failed" }), entry({}, { lastUpdate: { to: "2", result: "failed", message: "", at: "" } })])).toBe(3);
  });

  it("lists what is wrong with a machine's programs, and counts what nobody acknowledged", () => {
    const at = "2026-12-30T09:00:00Z";
    const e = entry({}, { state: "failed", lastUpdate: { to: "0.2.0", result: "failed", message: "no space left", at } });
    e.report.failedInstalls = [{ product: "vesper-oriel", name: "Vesper Oriel", outcome: { to: "0.2.0", result: "failed", message: "no network", at } }];
    const all = launcherAlerts(e);
    expect(all.map((a) => [a.key, a.text])).toEqual([
      ["stopped:m1:vesper", "Vesper has stopped."],
      [`update:m1:vesper:${at}`, "The update to 0.2.0 failed: no space left"],
      [`install:m1:vesper-oriel:${at}`, "Adding Vesper Oriel 0.2.0 failed: no network"],
    ]);
    expect(attentionCount([e], new Set(all.slice(0, 2).map((a) => a.key)))).toBe(1);
    expect(attentionCount([e], new Set(all.map((a) => a.key)))).toBe(0);
    expect(launcherAlerts(entry())).toEqual([]);
  });

  it("formats numbers, platforms and times", () => {
    expect(bytes(512)).toBe("512 B");
    expect(bytes(48_211_456)).toBe("46.0 MB");
    expect(bytes(undefined)).toBe("–");
    expect(platformLabel("windows-x86_64")).toBe("Windows (x86_64)");
    expect(roleLabel("siteManager")).toBe("Site Manager");
    expect(roleLabel("somethingNew")).toBe("somethingNew");
    expect(productName("oriel")).toBe("Vesper Oriel");
    expect(productName("vesper-mosaic-display")).toBe("Vesper Mosaic");
    expect(productName("mosaic-display")).toBe("Vesper Mosaic");
    expect(seenAgo(10)).toBe("just now");
    expect(seenAgo(185)).toBe("3 min ago");
    expect(healthLine({ cpus: 8, cpuPercent: 12.4, memoryTotal: 16 * 2 ** 30, memoryAvailable: 8 * 2 ** 30, diskTotal: 100 * 2 ** 30, diskFree: 50 * 2 ** 30, gpus: ["amdgpu"] })).toBe(
      "CPU 12 % of 8 · memory 8.0 GB free of 16.0 GB · disk 50.0 GB free of 100 GB · GPU amdgpu",
    );
    expect(healthLine({ cpus: 4, gpus: [] })).toBe("4 CPUs");
  });

  it("groups packages by product", () => {
    const p = (product: string, version: string) => ({ id: version, product, version, platform: "linux-x86_64", fileName: "f", size: 1, sha256: "", keyId: "K", trustedComment: "", uploadedAt: "" });
    expect(byProduct([p("vesper", "0.2.0"), p("vesper", "0.1.0"), p("oriel", "0.1.0")]).map(([k, v]) => [k, v.length])).toEqual([
      ["vesper", 2],
      ["oriel", 1],
    ]);
  });

  it("says why an Add app failed, until it is queued again or installed", () => {
    const failed = { product: "vesper-oriel", name: "Vesper Oriel", outcome: { to: "0.2.0", result: "failed" as const, message: "apt couldn't install it (exit status: 100): E: Unable to correct problems", at: "2026-11-27T10:00:00Z" } };
    const e = entry({}, {});
    e.report.failedInstalls = [failed];
    expect(failedAdds(e).map((f) => f.text)).toEqual(["Adding Vesper Oriel 0.2.0 failed: apt couldn't install it (exit status: 100): E: Unable to correct problems"]);
    expect(attentionCount([e])).toBe(1);
    const rolled = entry();
    rolled.report.failedInstalls = [{ ...failed, outcome: { ...failed.outcome, result: "rolledBack", message: "" } }];
    expect(failedAdds(rolled)[0]!.text).toBe("Adding Vesper Oriel 0.2.0 failed: it didn't come up healthy and was taken out again");
    const again = entry({ pending: [{ type: "install", product: "vesper-oriel", version: "0.2.0" }] });
    again.report.failedInstalls = [failed];
    expect(failedAdds(again)).toEqual([]);
    const installed = entry({}, { product: "vesper-oriel", name: "Vesper Oriel", version: "0.2.0" });
    installed.report.failedInstalls = [failed];
    expect(failedAdds(installed)).toEqual([]);
    expect(failedAdds(entry())).toEqual([]);
  });

  it("names what was brought in from GitHub", () => {
    expect(broughtIn("vesper-idn-node 0.3.8 for linux-x86_64")).toBe("IDN Node (retired) 0.3.8 for Linux (x86_64)");
    expect(broughtIn("vesper-oriel 0.1.0 for windows-x86_64")).toBe("Vesper Oriel 0.1.0 for Windows (x86_64)");
    expect(broughtIn("something else")).toBe("something else");
  });

  it("words Add app and the GitHub check", () => {
    const e = entry({ pending: [{ type: "install", product: "vesper-oriel", version: "0.2.0" }] });
    expect(queuedAdds(e)).toEqual(["Adding Vesper Oriel 0.2.0 (queued)"]);
    expect(pendingFor(e, "vesper-oriel")).toBe("Adding 0.2.0 queued: its Launcher takes it within 30 seconds");
    expect(productName("vesper-idn-node")).toBe("IDN Node (retired)");
    expect(productName("vesper-launcher-tray")).toBe("Vesper Launcher tray (retired)");
    const c = { product: "vesper", name: "Vesper", beta: "0.3.0-beta1", platforms: ["linux-x86_64"], sources: ["channel", "github"] };
    expect(addVersion(c)).toBe("0.3.0-beta1");
    expect(addVersion({ ...c, stable: "0.2.0" })).toBe("0.2.0");
    expect(sourcesText(c)).toBe("the update channel or GitHub");
    const p = { id: "1", product: "vesper", version: "0.2.0", platform: "linux-x86_64", fileName: "f", size: 1, sha256: "", keyId: "K", trustedComment: "", uploadedAt: "" };
    expect(packageSource(p)).toBe("Uploaded");
    expect(packageSource({ ...p, source: "github" })).toBe("GitHub");
    const settings = { enabled: true, repository: "example/vesper", channel: "stable" as const, intervalHours: 6 };
    const when = (iso: string) => iso.slice(11, 16);
    expect(githubLine({ settings, added: [], checking: false }, when)).toBe("Not checked yet");
    expect(githubLine({ settings, added: [], checking: false, lastCheck: "2026-11-27T10:02:00Z", lastSuccess: "2026-11-27T10:02:00Z", nextCheck: "2026-11-27T16:02:00Z" }, when)).toBe("Last checked 10:02 · next 16:02");
    expect(githubLine({ settings, added: [], checking: true }, when)).toBe("Checking GitHub now…");
    expect(githubLine({ settings: { ...settings, enabled: false }, added: [], checking: false }, when)).toBe("Off: new releases aren't looked for.");
  });
});
