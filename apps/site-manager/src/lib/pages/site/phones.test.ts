import { describe, expect, it } from "vitest";
import type { Phone } from "$protocol";
import { comesBackWithCode, dateValue, expiryOf, givenChip, givenText, mayMakeCode, mixesChip, mixesText, newCodeWarning, pageOf, pairedNow, phoneKind, phoneStatus } from "./phones";

const NOW = Date.parse("2026-12-29T12:00:00Z");
const phone = (over: Partial<Phone> = {}): Phone => ({ id: "a", name: "Drums", user: "phone:a", kind: "phone", state: "active", createdMs: 1, pairedMs: 2, onExpiry: "archive", connected: false, mixes: [], packs: [], ...over });

describe("a phone in words", () => {
  it("says how it is; one that is off is no fault", () => {
    expect(phoneStatus(phone({ connected: true }), NOW)).toEqual({ status: "ok", text: "Connected" });
    expect(phoneStatus(phone({ lastSeenMs: NOW - 5 * 60_000 }), NOW)).toMatchObject({ status: "off", text: expect.stringMatching(/^Last seen /) });
    expect(phoneStatus(phone(), NOW).text).toBe("Not seen yet");
    expect(phoneStatus(phone({ state: "archived", connected: true }), NOW)).toEqual({ status: "off", text: "Archived" });
    expect(phoneStatus(phone({ state: "pending", codeExpiresMs: NOW + 1 }), NOW).text).toBe("Waiting for its code");
    expect(phoneStatus(phone({ state: "pending", codeExpiresMs: NOW - 1 }), NOW).text).toBe("Its code ran out");
  });
  it("names its model and its mixes, and says when they aren't known", () => {
    expect(phoneKind(phone())).toBe("Phone");
    expect(phoneKind(phone({ model: "Android 14 / Pixel 8" }))).toBe("Phone · Android 14 / Pixel 8");
    const two = phone({ mixes: [{ mix: "d", name: "Drums" }, { mix: "k", name: "Keys" }] });
    expect(mixesChip(two)).toBe("In-ear mixes: Drums, Keys");
    expect(mixesText(two)).toBe("In-ear mixes: Drums, Keys (given in Cantor | Live).");
    expect(mixesChip(phone())).toBeNull();
    expect(mixesText(phone())).toContain("No in-ear mixes yet");
    expect(mixesText(phone({ mixes: null }))).toContain("isn't running");
  });
  it("says of a browser which packs it sets", () => {
    const tablet = phone({ kind: "browser", model: "iPad · Safari", packs: [{ bus: 3, name: "Bass pack" }] });
    expect(phoneKind(tablet)).toBe("Browser · iPad · Safari");
    expect(givenChip(tablet)).toBe("Sets Bass pack");
    expect(givenText(tablet)).toBe("Sets Bass pack (given in Cantor | Live).");
    expect(givenChip({ ...tablet, packs: [] })).toBeNull();
    expect(givenText({ ...tablet, packs: [] })).toContain("No in-ear pack yet");
    expect(givenText({ ...tablet, packs: null })).toContain("isn't running");
    expect(givenText(phone())).toBe(mixesText(phone()));
    expect(newCodeWarning(tablet)).toContain("The browser paired as Drums");
  });
});

describe("a phone's code", () => {
  it("asks first only where a paired phone would stop", () => {
    expect(newCodeWarning(phone())).toContain("stops working at once");
    expect(newCodeWarning(phone({ state: "pending" }))).toBeNull();
  });
  it("is an operator's to make only for a phone that never paired", () => {
    const fresh = phone({ state: "pending", pairedMs: undefined });
    expect([mayMakeCode(fresh, false), mayMakeCode(phone(), false), mayMakeCode(phone(), true)]).toEqual([true, false, true]);
    expect(comesBackWithCode(fresh)).toBe(true);
    expect(comesBackWithCode(phone({ state: "archived" }))).toBe(false);
  });
  it("is typed on the mix page's address for a browser", () => {
    expect(pageOf("http://192.0.2.10:5555/mix/#ABCDE23456")).toBe("http://192.0.2.10:5555/mix/");
  });
  it("is done with once that phone has paired", () => {
    expect(pairedNow([phone({ state: "pending" })], "a")).toBeNull();
    expect(pairedNow([phone({ id: "b" })], "a")).toBeNull();
    expect(pairedNow([phone()], "a")?.name).toBe("Drums");
  });
});

describe("the date a phone stops", () => {
  it("is the end of the day picked, in this computer's time", () => {
    const ms = expiryOf("2026-12-24")!;
    expect(new Date(ms).getHours()).toBe(23);
    expect(dateValue(ms)).toBe("2026-12-24");
    expect(dateValue(undefined)).toBe("");
    expect(expiryOf("")).toBeNull();
    expect(expiryOf("tomorrow")).toBeUndefined();
  });
});
