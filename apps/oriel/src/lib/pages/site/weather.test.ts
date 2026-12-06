import { describe, expect, it } from "vitest";
import { WEATHER_ICONS, WEATHER_TOKENS, iconPrims, moonPoints, weatherIconSvg, weatherStatus } from "./weather";
import { contentKind, contentLabel } from "./signage";

describe("signage weather", () => {
  it("draws every icon as SVG inside its view box", () => {
    for (const name of WEATHER_ICONS) {
      const svg = weatherIconSvg(name, 32);
      expect(svg, name).toMatch(/^<svg [^>]*viewBox="0 0 100 100" width="32" height="32"/);
      for (const p of iconPrims(name)) {
        const [x, y, w, h] = p.b;
        expect(x >= 0 && y >= 0 && x + w <= 1.0001 && y + h <= 1.0001, `${name} ${p.b}`).toBe(true);
      }
    }
    expect(weatherIconSvg("tornado")).toBe("");
    expect(weatherIconSvg('"><script>')).toBe("");
    for (const [x, y] of moonPoints()) expect(x >= 0 && x <= 1 && y >= 0 && y <= 1).toBe(true);
  });

  it("lists the server's tokens", () => {
    const t = WEATHER_TOKENS.map((x) => x.token);
    expect(t).toHaveLength(17);
    expect(t).toContain("weather.temp");
    expect(t).toContain("weather.tomorrow.icon");
    expect(new Set(t).size).toBe(t.length);
  });

  it("says how the weather's reads go", () => {
    const now = 10_000_000;
    expect(weatherStatus(false, true, undefined, now)).toEqual({ status: "off", label: "Weather is off" });
    expect(weatherStatus(true, false, undefined, now).label).toBe("No place set");
    expect(weatherStatus(true, true, {}, now).label).toBe("Not read yet");
    expect(weatherStatus(true, true, { readAt: now - 5 * 60000 }, now)).toEqual({ status: "ok", label: "Updated 5 min ago" });
    expect(weatherStatus(true, true, { readAt: now - 3 * 3600000, problem: "timed out" }, now)).toEqual({ status: "warn", label: "Kept the forecast read 3 h ago: timed out" });
    expect(weatherStatus(true, true, { problem: "timed out" }, now)).toEqual({ status: "error", label: "timed out" });
  });

  it("names the weather item", () => {
    const names = { presentation: () => undefined, media: () => undefined, feeds: [] };
    expect(contentKind({ kind: "weather" })).toBe("Weather");
    expect(contentLabel({ kind: "weather" }, names)).toBe("The weather now and the next days");
  });
});
