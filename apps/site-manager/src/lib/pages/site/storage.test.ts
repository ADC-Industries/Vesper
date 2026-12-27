import { describe, expect, it } from "vitest";
import type { StorageLocation } from "$protocol";
import { KINDS, addBody, changeBody, draftOfLocation, holdLine, limitOfMbit, locationChanged, locationProblems, mbitOfLimit, newDraft, pastedLooksRight, placeChanged, remoteLine, rotateAdvice, signInNeeded, stateLine, type LocationDraft } from "./storage";

const NOW = Date.UTC(2026, 11, 15, 12, 0, 0);
const s3 = (over: Partial<StorageLocation> = {}): StorageLocation => ({
  id: "loc-1",
  name: "Offsite",
  remote: { kind: "s3", provider: "Wasabi", endpoint: "https://s3.example.invalid", region: "eu-1", bucket: "church-backup", accessKey: "…7890", signInSet: true },
  limit: "2441K",
  state: "ok",
  usedBy: [],
  ...over,
});
const smb: StorageLocation = { id: "loc-2", name: "NAS", remote: { kind: "smb", host: "nas.example.invalid", share: "media", user: "backup", signInSet: true }, limit: "", state: "neverUsed", usedBy: [] };
const fresh = (over: Partial<LocationDraft["remote"]>): LocationDraft => ({ ...newDraft(), name: "New", remote: { ...newDraft().remote, ...over } });

describe("the speed cap", () => {
  it("is typed in Mbit/s, sent as rclone's KiB a second, and read back", () => {
    expect(limitOfMbit("")).toBe("");
    expect(limitOfMbit("20")).toBe("2441K");
    expect(limitOfMbit("2,5")).toBe("305K");
    expect(limitOfMbit("0")).toBeNull();
    expect(limitOfMbit("fast")).toBeNull();
    expect(mbitOfLimit("2441K")).toBe("20");
    expect(mbitOfLimit("")).toBe("");
    expect(mbitOfLimit("off")).toBe("");
  });
});

describe("a new location", () => {
  it("offers every kind", () => expect(KINDS.map((k) => k.value)).toEqual(["drive", "s3", "smb", "folder", "rclone"]));
  it("needs a name of its own, its place and its sign-in", () => {
    expect(Object.keys(locationProblems(fresh({ kind: "s3" }), null, []))).toEqual(["bucket", "accessKey", "secretKey"]);
    expect(Object.keys(locationProblems(fresh({ kind: "smb", user: "backup" }), null, []))).toEqual(["host", "share", "password"]);
    expect(locationProblems(fresh({ kind: "smb", host: "nas", share: "media" }), null, [])).toEqual({});
    expect(locationProblems(fresh({ kind: "folder" }), null, []).path).toBeTruthy();
    expect(locationProblems(fresh({ kind: "rclone" }), null, []).connection).toBeTruthy();
    expect(locationProblems({ ...fresh({ kind: "folder", path: "/mnt/x" }), name: "offsite" }, null, [s3()]).name).toContain("Another");
    expect(locationProblems({ ...newDraft(), name: "" }, null, []).name).toBeTruthy();
  });
  it("is sent trimmed, its password as typed", () => {
    const b = addBody({ ...fresh({ kind: "smb", host: " nas ", share: "media", password: " p " }), name: " NAS ", speed: "20" });
    expect(b.name).toBe("NAS");
    expect(b.limit).toBe("2441K");
    expect(b.remote.host).toBe("nas");
    expect(b.remote.password).toBe(" p ");
  });
});

describe("a changed location", () => {
  it("never holds the sign-in, and sends only what changed", () => {
    const l = s3();
    const d = draftOfLocation(l);
    expect(d.remote.accessKey).toBe("");
    expect(locationChanged(d, l)).toBe(false);
    d.name = "Offsite 2";
    expect(changeBody(d, l)).toEqual({ moved: false, name: "Offsite 2" });
    d.speed = "";
    expect(changeBody(d, l).limit).toBe("");
  });
  it("keeps the sign-in for another folder, asks again for another server", () => {
    const l = s3();
    const d = draftOfLocation(l);
    d.remote.path = "church";
    expect(signInNeeded(d, l)).toBe(false);
    expect(locationProblems(d, l, [l])).toEqual({});
    expect(placeChanged(d, l)).toBe(true);
    d.remote.endpoint = "https://other.example.invalid";
    expect(signInNeeded(d, l)).toBe(true);
    expect(locationProblems(d, l, [l]).secretKey).toContain("again");
    const n = draftOfLocation(smb);
    n.remote.password = "new";
    expect(placeChanged(n, smb)).toBe(false);
    expect(locationChanged(n, smb)).toBe(true);
    n.remote.host = "nas2.example.invalid";
    expect(placeChanged(n, smb)).toBe(true);
  });
  it("takes one new S3 key only with the other", () => {
    const l = s3();
    const d = draftOfLocation(l);
    d.remote.accessKey = "AKIAEXAMPLE0002";
    expect(locationProblems(d, l, [l]).secretKey).toBeTruthy();
  });
});

describe("in words", () => {
  it("names the place without a sign-in", () => {
    expect(remoteLine(s3().remote)).toBe("S3 storage: church-backup at https://s3.example.invalid · key …7890");
    expect(remoteLine(smb.remote)).toBe("Network share: \\\\nas.example.invalid\\media · as backup");
    expect(remoteLine({ kind: "drive", path: "IDN", signInSet: true })).toBe("Google Drive, folder “IDN”");
  });
  it("says how it does", () => {
    expect(stateLine(s3({ lastOk: NOW / 1000 - 120 }), NOW).text).toBe("Works · last used 2 min ago");
    expect(stateLine(s3({ state: "refused", error: "the key was refused" }), NOW)).toEqual({ status: "error", text: "The sign-in was refused: the key was refused" });
    expect(stateLine(smb, NOW).status).toBe("off");
  });
  it("says that transfers are paused, and until when", () => {
    expect(holdLine({ mode: "normal" }, NOW)).toBeNull();
    expect(holdLine({ mode: "paused", liftsAt: NOW / 1000 + 3600, auto: true }, NOW)).toContain("while a service is on");
    expect(holdLine({ mode: "paused", liftsAt: NOW / 1000 + 3600 }, NOW)).toMatch(/^Uploads and downloads are paused until /);
    expect(holdLine({ mode: "slow", limit: "2441K" }, NOW)).toBe("Uploads and downloads are held to 20 Mbit/s");
  });
  it("says how to change the keys after a machine left", () => {
    expect(rotateAdvice("s3")).toMatch(/new access key/);
    expect(rotateAdvice("drive")).toMatch(/Sign in to Google again/);
  });
  it("knows the address Google's sign-in ends on", () => {
    expect(pastedLooksRight("http://127.0.0.1:53682/?state=x&code=4/abc")).toBe(true);
    expect(pastedLooksRight("https://accounts.google.com/?code=x")).toBe(false);
  });
});
