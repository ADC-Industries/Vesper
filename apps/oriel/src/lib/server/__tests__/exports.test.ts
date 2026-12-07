import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiRequestError, RestClient } from "@vesper/client";
import { defaultPaper, exportSlides, fileNameFrom, orderKey, orderOfService, orderParams, sizeLabel } from "../exports";

afterEach(() => vi.unstubAllGlobals());

describe("exports", () => {
  it("labels sizes in the canvas's aspect", () => {
    expect(sizeLabel(1920, { width: 1920, height: 1080 })).toBe("1920 × 1080");
    expect(sizeLabel(1280, { width: 1024, height: 768 })).toBe("1280 × 960");
    expect(sizeLabel(3840, null)).toBe("3840 × 2160");
  });

  it("reads the download's name, the UTF-8 one first", () => {
    expect(fileNameFrom(`attachment; filename="Caf_ Song.pdf"; filename*=UTF-8''Caf%C3%A9%20Song.pdf`, "x")).toBe("Café Song.pdf");
    expect(fileNameFrom(`attachment; filename="Plain.zip"`, "x")).toBe("Plain.zip");
    expect(fileNameFrom(null, "Fallback.pdf")).toBe("Fallback.pdf");
  });

  it("tells order-of-service previews apart by playlist and options", () => {
    const q = { lyrics: false, ccli: true, notes: false, paper: "letter" as const };
    expect(orderKey("pl1", q)).toBe(orderKey("pl1", { ...q }));
    expect(orderKey("pl1", { ...q, lyrics: true })).not.toBe(orderKey("pl1", q));
    expect(orderKey("pl2", q)).not.toBe(orderKey("pl1", q));
  });

  it("picks Letter paper where it is used", () => {
    expect(defaultPaper("en-US")).toBe("letter");
    expect(defaultPaper("es-MX")).toBe("letter");
    expect(defaultPaper("en-GB")).toBe("a4");
    expect(defaultPaper("de")).toBe("a4");
    expect(defaultPaper(undefined)).toBe("a4");
  });

  it("asks for the export with the token and reports the server's error", async () => {
    const rest = new RestClient({ baseUrl: "http://192.0.2.5:5555", token: () => "tok" });
    const fetch = vi.fn(async () => new Response(JSON.stringify({ error: { code: "badRequest", message: "the presentation has no slides to export" } }), { status: 400 }));
    vi.stubGlobal("fetch", fetch);
    await expect(exportSlides(rest, "p1", "png", 1280)).rejects.toBeInstanceOf(ApiRequestError);
    const url = new URL((fetch.mock.calls[0] as unknown as [string])[0]);
    expect(url.pathname).toBe("/api/v1/presentations/p1/export");
    expect(url.searchParams.get("format")).toBe("png");
    expect(url.searchParams.get("w")).toBe("1280");
    expect(url.searchParams.get("token")).toBe("tok");

    fetch.mockImplementationOnce(async () => new Response(new Blob(["%PDF-"]), { status: 200, headers: { "Content-Disposition": `attachment; filename="Deck.pdf"` } }));
    const f = await exportSlides(rest, "p1", "pdf", 1920);
    expect(f.fileName).toBe("Deck.pdf");
    expect(await f.blob.text()).toBe("%PDF-");
  });

  it("asks for the order of service with its options", async () => {
    const calls: string[] = [];
    const rest = new RestClient({
      baseUrl: "http://192.0.2.5:5555",
      token: () => null,
      fetch: async (u) => {
        calls.push(String(u));
        return new Response(JSON.stringify({ playlist: "pl", title: "T", items: [] }));
      },
    });
    const o = await orderOfService(rest, "pl", { lyrics: true, ccli: false, notes: true, paper: "a4" });
    expect(o.title).toBe("T");
    const url = new URL(calls[0]!);
    expect(url.pathname).toBe("/api/v1/playlists/pl/order-of-service");
    expect(Object.fromEntries(url.searchParams)).toEqual(orderParams({ lyrics: true, ccli: false, notes: true, paper: "a4" }));
  });
});
