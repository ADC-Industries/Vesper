import { describe, expect, it } from "vitest";
import { isAppOrigin, LOCAL_ADDRESS, startAddress } from "../address";

const page = (origin: string) => {
  const u = new URL(origin);
  return { protocol: u.protocol, hostname: u.hostname, origin: u.origin };
};

describe("startAddress", () => {
  it("browser build: the server the page came from", () => {
    expect(startAddress(null, page("http://192.0.2.10:5555/"), false)).toBe("http://192.0.2.10:5555");
  });

  it("desktop app on Linux (custom scheme page): the server on this PC", () => {
    expect(startAddress(null, page("tauri://localhost/"), true)).toBe(LOCAL_ADDRESS);
    expect(LOCAL_ADDRESS).toBe("127.0.0.1:5555");
  });

  it("desktop app on Windows (http://tauri.localhost page): the server on this PC, never the page", () => {
    expect(startAddress(null, page("http://tauri.localhost/"), true)).toBe(LOCAL_ADDRESS);
    // Even where the desktop shell isn't detected, its page origin is no server.
    expect(startAddress(null, page("http://tauri.localhost/"), false)).toBe(LOCAL_ADDRESS);
  });

  it("the desktop app's dev server page isn't a server either", () => {
    expect(startAddress(null, page("http://localhost:5173/"), true)).toBe(LOCAL_ADDRESS);
  });

  it("the last server first; a remembered app origin is ignored", () => {
    expect(startAddress("http://192.0.2.20:5555", page("http://tauri.localhost/"), true)).toBe("http://192.0.2.20:5555");
    expect(startAddress("http://192.0.2.20:5555", page("http://192.0.2.10:5555/"), false)).toBe("http://192.0.2.20:5555");
    expect(startAddress("http://tauri.localhost", page("http://tauri.localhost/"), true)).toBe(LOCAL_ADDRESS);
  });

  it("no page location (tests, workers): the server on this PC", () => {
    expect(startAddress(null, null, false)).toBe(LOCAL_ADDRESS);
  });

  it("knows the app origin by URL or host", () => {
    expect(isAppOrigin("http://tauri.localhost")).toBe(true);
    expect(isAppOrigin("TAURI.LOCALHOST")).toBe(true);
    expect(isAppOrigin("http://192.0.2.10:5555")).toBe(false);
  });
});
