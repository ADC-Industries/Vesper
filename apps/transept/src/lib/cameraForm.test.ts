import { describe, expect, it } from "vitest";
import type { LiveSource } from "$protocol";
import {
  DEFAULT_PORT,
  controlText,
  formField,
  formFrom,
  newForm,
  nextName,
  sourceChoices,
  toPayload,
  transportsFor,
  validate,
  withControl,
  withModel,
  withTransport,
  type CameraForm,
} from "./cameraForm";

const visca = (over: Partial<CameraForm> = {}): CameraForm => ({ ...withControl(newForm(), "visca"), address: "192.0.2.20", ...over });

describe("defaults", () => {
  it("names a new camera with the first free number", () => {
    expect(nextName([])).toBe("Camera 1");
    expect(nextName(["camera 1", "Camera 2", "Wide"])).toBe("Camera 3");
  });

  it("starts a new camera generic, not moved, with TCP's port and 1000 ms ready", () => {
    const f = newForm(["Camera 1"]);
    expect(f).toMatchObject({ name: "Camera 2", model: "generic", control: "none", transport: "tcp", port: "5678", replyTimeoutMs: "1000" });
  });

  it("has each transport's default port", () => {
    expect(DEFAULT_PORT).toEqual({ ip: 52381, tcp: 5678, udp: 1259 });
  });

  it("moves the port with the transport unless one was typed", () => {
    let f = visca();
    f = withTransport(f, "udp");
    expect(f.port).toBe("1259");
    f = withTransport(f, "ip");
    expect(f.port).toBe("52381");
    f = withTransport({ ...f, port: "" }, "tcp");
    expect(f.port).toBe("5678");
    f = withTransport({ ...f, port: "6000" }, "udp");
    expect(f.port).toBe("6000");
  });

  it("offers PTZOptics TCP and UDP only, and moves it off VISCA over IP", () => {
    expect(transportsFor("ptzOptics").map((t) => t.value)).toEqual(["tcp", "udp"]);
    expect(transportsFor("generic").map((t) => t.value)).toEqual(["ip", "tcp", "udp"]);
    const f = withModel(withTransport(visca(), "ip"), "ptzOptics");
    expect(f.transport).toBe("tcp");
    expect(f.port).toBe("5678");
    expect(withModel(withTransport(visca(), "udp"), "ptzOptics").transport).toBe("udp");
  });

  it("reads a kept camera into the form, the port written in", () => {
    expect(formFrom({ name: "Band", model: "generic", source: "PTZ-3 (Band)", keepConnected: true, control: { kind: "visca", transport: "ip", address: "192.0.2.13" } })).toMatchObject({
      name: "Band",
      source: "PTZ-3 (Band)",
      keepConnected: true,
      control: "visca",
      transport: "ip",
      address: "192.0.2.13",
      port: "52381",
      replyTimeoutMs: "1000",
    });
    const f = formFrom({ name: "Wide", model: "generic", keepConnected: false, control: { kind: "network" } });
    expect(f).toMatchObject({ source: "", control: "network" });
  });
});

describe("validate", () => {
  it("passes a good camera", () => {
    expect(validate(visca())).toEqual({});
    expect(validate({ ...newForm(), source: "BOOTH (Cam)", control: "network" })).toEqual({});
  });

  it("needs a name, at most 64 characters, not taken (ignoring case)", () => {
    expect(validate({ ...newForm(), name: "  " }).name).toBeTruthy();
    expect(validate({ ...newForm(), name: "x".repeat(65) }).name).toContain("64");
    expect(validate({ ...newForm(), name: "x".repeat(64) }).name).toBeUndefined();
    expect(validate({ ...newForm(), name: "wide " }, ["Wide"]).name).toContain("already");
  });

  it("needs a source for network control", () => {
    expect(validate({ ...newForm(), control: "network" }).control).toBeTruthy();
  });

  it("checks the VISCA address, port and reply timeout", () => {
    expect(validate(visca({ address: "" })).address).toBeTruthy();
    expect(validate(visca({ address: "192.0.2.20:5678" })).address).toContain("port");
    expect(validate(visca({ address: "fe80::1" })).address).toBeUndefined();
    expect(validate(visca({ address: "cam-1.local" })).address).toBeUndefined();
    expect(validate(visca({ port: "0" })).port).toBeTruthy();
    expect(validate(visca({ port: "65536" })).port).toBeTruthy();
    expect(validate(visca({ port: "12a" })).port).toBeTruthy();
    expect(validate(visca({ port: "" })).port).toBeUndefined();
    expect(validate(visca({ replyTimeoutMs: "49" })).replyTimeoutMs).toBeTruthy();
    expect(validate(visca({ replyTimeoutMs: "60001" })).replyTimeoutMs).toBeTruthy();
    expect(validate(visca({ replyTimeoutMs: "50" })).replyTimeoutMs).toBeUndefined();
    expect(validate(visca({ replyTimeoutMs: "60000" })).replyTimeoutMs).toBeUndefined();
  });

  it("refuses VISCA over IP for PTZOptics", () => {
    expect(validate(visca({ model: "ptzOptics", transport: "ip" })).transport).toBeTruthy();
  });

  it("ignores VISCA fields when the camera isn't moved over VISCA", () => {
    expect(validate({ ...newForm(), address: "", port: "x" })).toEqual({});
  });
});

describe("toPayload", () => {
  it("sends a VISCA camera whole, trimmed, numbers as numbers, presets left out", () => {
    expect(toPayload(visca({ name: " Pulpit ", model: "ptzOptics", source: " PTZ-2 (Pulpit) ", address: " 192.0.2.12 ", replyTimeoutMs: "1500" }))).toEqual({
      name: "Pulpit",
      model: "ptzOptics",
      source: "PTZ-2 (Pulpit)",
      keepConnected: false,
      control: { kind: "visca", transport: "tcp", address: "192.0.2.12", port: 5678, replyTimeoutMs: 1500 },
    });
  });

  it("leaves out an empty source, port and timeout", () => {
    expect(toPayload(visca({ port: "", replyTimeoutMs: "" }))).toEqual({
      name: "Camera 1",
      model: "generic",
      keepConnected: false,
      control: { kind: "visca", transport: "tcp", address: "192.0.2.20" },
    });
  });

  it("sends only the kind for none and network", () => {
    expect(toPayload({ ...newForm(), address: "x" }).control).toEqual({ kind: "none" });
    expect(toPayload({ ...newForm(), control: "network", source: "A (B)" })).toEqual({ name: "Camera 1", model: "generic", source: "A (B)", keepConnected: false, control: { kind: "network" } });
  });

  it("keeps a camera connected only when asked, and only one with a picture", () => {
    expect(newForm().keepConnected).toBe(false);
    expect(toPayload({ ...newForm(), source: "A (B)", keepConnected: true }).keepConnected).toBe(true);
    expect(toPayload({ ...newForm(), source: " ", keepConnected: true }).keepConnected).toBe(false);
  });
});

describe("server fields and words", () => {
  it("maps error.field onto the form", () => {
    expect(formField("name")).toBe("name");
    expect(formField("source")).toBe("source");
    expect(formField("control")).toBe("control");
    expect(formField("control.transport")).toBe("transport");
    expect(formField("control.address")).toBe("address");
    expect(formField("control.port")).toBe("port");
    expect(formField("control.replyTimeoutMs")).toBe("replyTimeoutMs");
    expect(formField("presets")).toBeNull();
    expect(formField(null)).toBeNull();
  });

  it("describes a control", () => {
    expect(controlText({ kind: "none" })).toBe("Not moved from here");
    expect(controlText({ kind: "visca", transport: "ip", address: "192.0.2.13" })).toBe("VISCA over IP (Sony) · 192.0.2.13:52381");
    expect(controlText({ kind: "visca", transport: "tcp", address: "fe80::1", port: 6000 })).toBe("VISCA over TCP · [fe80::1]:6000");
  });

  it("offers IDN sources, on the network first, filtered by what is typed", () => {
    const src = (name: string, over: Partial<LiveSource> = {}): LiveSource => ({ name, idn: true, listed: true, status: "idle", ...over });
    const list = [src("ZED (Cam)"), src("omt:STUDIO (Program)", { omt: true }), src("192.0.2.9:5961", { listed: false }), src("ALPHA (Cam)", { address: "192.0.2.5:5961", width: 1920, height: 1080 })];
    expect(sourceChoices(list).map((c) => c.name)).toEqual(["ALPHA (Cam)", "ZED (Cam)", "192.0.2.9:5961"]);
    expect(sourceChoices(list)[0]!.detail).toBe("192.0.2.5:5961 · 1920×1080");
    expect(sourceChoices(list)[2]!.detail).toBe("not on the network now");
    expect(sourceChoices([src("CAM (1)", { idn: false, outside: true })])[0]!.detail).toBe("not in the site, not encrypted");
    expect(sourceChoices(list, "zed").map((c) => c.name)).toEqual(["ZED (Cam)"]);
    expect(sourceChoices(list, "192.0.2.5").map((c) => c.name)).toEqual(["ALPHA (Cam)"]);
  });
});
