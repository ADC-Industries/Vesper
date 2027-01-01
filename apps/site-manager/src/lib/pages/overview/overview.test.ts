import { describe, expect, it } from "vitest";
import { attentionItems, type OverviewFacts } from "./overview";

const quiet: OverviewFacts = { setup: "none", needAttention: 0, offline: 0, broken: [], crashed: 0, waiting: 0, failedRestores: 0, cloud: null };

describe("Overview's Needs attention", () => {
  it("is empty when all is well", () => {
    expect(attentionItems(quiet)).toEqual([]);
  });
  it("puts what is broken first and leads to the page that deals with it", () => {
    const items = attentionItems({ ...quiet, setup: "wizard", offline: 2, waiting: 1, cloud: "error" });
    expect(items.map((i) => i.page)).toEqual(["devices", "cloud", "setup", "devices"]);
    expect(items[0]?.text).toBe("2 devices are offline.");
    expect(items[3]?.text).toBe("1 device is waiting to be let in.");
  });
  it("names each machine something doesn't work on, before the rest, and opens it", () => {
    const broken = [
      { key: "d-a", name: "Chapel Box", problems: 2 },
      { key: "m-b", name: "Booth A", problems: 1 },
    ];
    const items = attentionItems({ ...quiet, needAttention: 1, broken });
    expect(items.map((i) => i.text)).toEqual(["Chapel Box has 2 problems.", "Booth A has 1 problem.", "1 device needs attention."]);
    expect(items[0]).toMatchObject({ page: "devices", tone: "error", machine: "d-a" });
  });
  it("counts one and many", () => {
    expect(attentionItems({ ...quiet, crashed: 1 })[0]).toMatchObject({ page: "logs", text: "1 service on this server isn't running." });
    expect(attentionItems({ ...quiet, needAttention: 1 })[0]?.text).toBe("1 device needs attention.");
    expect(attentionItems({ ...quiet, waiting: 3 })[0]?.text).toBe("3 devices are waiting to be let in.");
  });
});
