import { describe, expect, it } from "vitest";
import { attentionItems, type OverviewFacts } from "./overview";

const quiet: OverviewFacts = { setup: "none", needAttention: 0, offline: 0, joinRequests: 0, pairings: 0, updates: 0, failedRestores: 0, cloud: null };

describe("Overview's Needs attention", () => {
  it("is empty when all is well", () => {
    expect(attentionItems(quiet)).toEqual([]);
  });
  it("puts what is broken first and leads to the page that deals with it", () => {
    const items = attentionItems({ ...quiet, setup: "wizard", offline: 2, pairings: 1, cloud: "error" });
    expect(items.map((i) => i.page)).toEqual(["devices", "cloud", "setup", "pcs"]);
    expect(items[0]?.text).toBe("2 devices are offline.");
    expect(items[3]?.text).toBe("1 PC is waiting to be approved.");
  });
  it("counts one and many", () => {
    expect(attentionItems({ ...quiet, needAttention: 1 })[0]?.text).toBe("1 device needs attention.");
    expect(attentionItems({ ...quiet, updates: 3 })[0]?.text).toBe("3 computers need a look in Updates.");
  });
});
