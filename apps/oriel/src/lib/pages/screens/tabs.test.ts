import { describe, expect, it } from "vitest";
import { screensTab, screensTabs } from "./tabs";

describe("the Screens page's tabs", () => {
  it("has Channels only where the server runs display boxes", () => {
    expect(screensTabs(true).map((t) => t.label)).toEqual(["Screens", "Displays", "Channels", "Looks"]);
    expect(screensTabs(false).map((t) => t.label)).toEqual(["Screens", "Displays", "Looks"]);
  });

  it("keeps the tab picked, or Displays where the server hasn't it", () => {
    expect(screensTab("channels", true)).toBe("channels");
    expect(screensTab("channels", false)).toBe("displays");
    expect(screensTab("looks", false)).toBe("looks");
  });
});
