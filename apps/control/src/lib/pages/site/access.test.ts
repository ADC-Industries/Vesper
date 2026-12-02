import { describe, expect, it } from "vitest";
import type { SitePc, SiteSession } from "$protocol";
import {
  ACCESS_SETUPS,
  accessName,
  adminPasswordProblem,
  codesStale,
  defaultApproveRole,
  lastSeenText,
  pcApps,
  removePcText,
  rollingRoleText,
  secondsLeft,
  setupSwitchProblem,
  windowLine,
} from "./access";

const NOW = Date.parse("2026-11-30T15:00:00Z");
const pc = (p: Partial<SitePc>): SitePc => ({ id: "pc-1", name: "Booth PC", role: "operator", orielState: "inUse", pairedAt: "2026-11-01T10:00:00Z", ...p });
const key = { keyId: "k1", createdAt: "2026-11-01T10:00:00Z" };

describe("access setups", () => {
  it("offers the three setups with plain names", () => {
    expect(ACCESS_SETUPS.map((a) => a.value)).toEqual(["open", "operatorPcs", "users"]);
    expect(accessName("operatorPcs")).toBe("Operator PCs + admin password");
    expect(accessName("users")).toBe("Full users");
  });

  it("says what is missing before switching: the admin password, an admin user", () => {
    const users = [{ role: "operator" as const }];
    expect(setupSwitchProblem("operatorPcs", { adminPasswordSet: false, users })).toContain("Set the admin password first");
    expect(setupSwitchProblem("operatorPcs", { adminPasswordSet: true, users })).toBeNull();
    expect(setupSwitchProblem("users", { adminPasswordSet: true, users })).toContain("Admin role");
    expect(setupSwitchProblem("users", { adminPasswordSet: false, users: [...users, { role: "admin" }] })).toBeNull();
    expect(setupSwitchProblem("open", { adminPasswordSet: false, users: [] })).toBeNull();
  });

  it("checks the admin password form: the current one once one is set, 8 characters, typed twice", () => {
    expect(adminPasswordProblem({ current: "", password: "blue lantern", again: "blue lantern" }, true)).toContain("has now");
    expect(adminPasswordProblem({ current: "", password: "short", again: "short" }, false)).toContain("at least 8");
    expect(adminPasswordProblem({ current: "", password: "blue lantern", again: "blue lanterns" }, false)).toContain("differ");
    expect(adminPasswordProblem({ current: "old password", password: "blue lantern", again: "blue lantern" }, true)).toBeNull();
    // Characters, not bytes.
    expect(adminPasswordProblem({ current: "", password: "ééééééé", again: "ééééééé" }, false)).toContain("at least 8");
  });
});

describe("this window's line", () => {
  const base = { signedIn: false, unlocked: false, pc: { id: "pc-1", name: "Booth PC", role: "operator" as const } };
  it("tells each setup apart, and an unlock is this window's only", () => {
    expect(windowLine({ ...base, access: "open", role: "admin" })).toContain("nothing to unlock");
    expect(windowLine({ ...base, access: "operatorPcs", role: "operator" })).toBe("This PC acts as Operator. Unlock admin for admin actions in this window.");
    const unlocked: SiteSession = { ...base, access: "operatorPcs", role: "admin", unlocked: true, unlockSecondsLeft: 1500 };
    expect(windowLine(unlocked)).toBe("Admin is unlocked in this window: it locks after 25 min without an admin action. Other windows aren't unlocked.");
    expect(windowLine({ ...base, access: "users", role: "viewer" })).toContain("can only view");
    expect(windowLine({ ...base, access: "users", role: "operator", userRole: "operator", user: "sam.ops", signedIn: true })).toBe("Signed in as sam.ops (Operator) in this window.");
    expect(windowLine({ access: "users", role: "admin", signedIn: false, unlocked: false })).toContain("server machine");
  });
});

describe("pairing codes", () => {
  it("counts down from when they were read, and asks again once one ran out", () => {
    const read = NOW;
    const rolling = { code: "482913", role: "operator" as const, kind: "rolling" as const, expiresInSeconds: 90 };
    const minted = { code: "715002", role: "admin" as const, kind: "minted" as const, expiresInSeconds: 600, id: 3 };
    expect(secondsLeft(rolling, read, NOW + 30_500)).toBe(60);
    expect(secondsLeft(rolling, read, NOW + 200_000)).toBe(0);
    expect(codesStale([rolling, minted], read, NOW + 89_000)).toBe(false);
    expect(codesStale([rolling, minted], read, NOW + 90_000)).toBe(true);
    expect(codesStale([null, minted], read, NOW + 90_000)).toBe(false);
    expect(codesStale([], read, NOW)).toBe(false);
  });

  it("explains the rolling code's role: Admin until the site is set up, then Operator", () => {
    expect(rollingRoleText({ role: "admin" })).toContain("isn't set up yet");
    expect(rollingRoleText({ role: "operator" })).toContain("becomes an Operator PC");
  });
});

describe("PC rows", () => {
  it("lists each PC's app keys", () => {
    expect(pcApps(pc({ launcher: key, oriel: key, orielState: "inUse" })).map((a) => [a.text, a.state])).toEqual([
      ["Launcher", "ok"],
      ["Oriel", "ok"],
    ]);
    expect(pcApps(pc({ launcher: key, oriel: key, orielState: "notInstalled" })).map((a) => a.text)).toEqual(["Launcher", "Oriel not installed yet"]);
    expect(pcApps(pc({ launcher: key, orielState: "none" })).map((a) => [a.text, a.state])).toEqual([
      ["Launcher", "ok"],
      ["No Oriel (a display PC)", "none"],
    ]);
    expect(pcApps(pc({ oriel: key, browser: true })).map((a) => a.text)).toEqual(["Oriel in a browser"]);
  });

  it("last seen, and what Remove does", () => {
    expect(lastSeenText(pc({}), NOW)).toBe("Not yet");
    expect(lastSeenText(pc({ lastSeen: new Date(NOW - 3 * 60_000).toISOString() }), NOW)).toContain("3 min");
    const both = removePcText(pc({ launcher: key, oriel: key }), false);
    expect(both).toContain("its Launcher's and Oriel's");
    expect(both).toContain("pair again later");
    expect(removePcText(pc({ oriel: key }), true)).toContain("This is this PC");
  });

  it("an approval gives Admin while the site isn't set up, else Operator", () => {
    expect(defaultApproveRole({ setUp: false })).toBe("admin");
    expect(defaultApproveRole({ setUp: true })).toBe("operator");
    expect(defaultApproveRole(null)).toBe("operator");
  });
});
