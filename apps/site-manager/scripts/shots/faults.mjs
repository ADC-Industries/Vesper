// Shots of what is wrong on each machine (see scripts/shots.mjs for `ctx`), on the synthetic
// servers of apps/oriel/test/stub/routes/faults.mjs: Overview's entry for the machine with an
// error, which opens its details in Devices; that machine's two open problems (one its Launcher's:
// an app that couldn't be installed), the one somebody acknowledged and the program that
// crashed and runs again, and the counts on the rows; one acknowledged there and undone again, and
// the whole machine from Overview; one with nothing wrong, one that is
// offline, a display with a warning; a server too old to say, and one out of reach.
export default async function ({ page, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true });
  await ctl("site", { local: true });
  await ctl("faults", { reset: true });
  const row = (name) => page.getByTestId("site-device").filter({ hasText: name });
  const panel = page.getByTestId("machine-problems");
  const problems = panel.getByTestId("machine-problem");
  const open = async (name) => {
    const b = row(name).getByRole("button", { name: "Details" });
    if ((await b.getAttribute("aria-expanded")) !== "true") await b.click();
    await panel.waitFor({ timeout: 5000 });
  };
  const seen = async (name) => {
    await panel.scrollIntoViewIfNeeded();
    await settle(300);
    await shot(name);
  };
  try {
    await step("problems: Overview names the machine and opens it", async () => {
      await reopen("overview");
      const line = page.getByTestId("attention").locator(".st-row").filter({ hasText: "Chapel Box has 2 problems." });
      await line.waitFor({ timeout: 5000 });
      const text = await page.getByTestId("attention").textContent();
      if (/Lobby Display has|Booth A has/.test(text)) throw new Error(`a machine without errors is named: ${text}`);
      await settle(300);
      await shot("faults-overview");
      await line.getByRole("button", { name: "Open Devices" }).click();
      await problems.first().waitFor({ timeout: 5000 });
      if ((await row("Chapel Box").getByRole("button", { name: "Details" }).getAttribute("aria-expanded")) !== "true") throw new Error("Chapel Box's panel isn't the open one");
    });
    await step("problems: two, and a program that restarted", async () => {
      if ((await problems.count()) !== 2) throw new Error(`${await problems.count()} problems, not 2`);
      const first = await problems.first().textContent();
      if (!first.includes("isn't connected") || !first.includes("Sound desk · since")) throw new Error(`the error isn't first: ${first}`);
      const again = await panel.getByTestId("program-restarted").textContent();
      if (!again.startsWith("Livestream switcher: crashed 3 times in the last hour, last at ")) throw new Error(again);
      if ((await row("Chapel Box").getByTestId("device-count").textContent()) !== "2") throw new Error("Chapel Box's count isn't 2");
      if ((await row("Lobby Display").getByTestId("device-count").textContent()) !== "1") throw new Error("Lobby Display's count isn't 1");
      if (await row("Booth A").getByTestId("device-count").count()) throw new Error("Booth A has a count");
      await seen("faults-two");
    });
    await step("problems: one acknowledged before, another one now, and Undo", async () => {
      const done = panel.getByTestId("acknowledged");
      const lines = done.getByTestId("acknowledged-alert");
      await done.getByText("Acknowledged (1)").click();
      const line = await lines.first().textContent();
      if (!line.includes("The clock isn't in step") || !line.includes("Acknowledged by Booth PC, ")) throw new Error(`who and when: ${line}`);
      if (!/couldn't install it/.test(await problems.nth(1).textContent())) throw new Error("the app that couldn't be installed isn't listed");
      await seen("alerts-one-acknowledged");
      await problems.first().getByRole("button", { name: /^Acknowledge/ }).click();
      await done.getByText("Acknowledged (2)").waitFor({ timeout: 5000 });
      if ((await problems.count()) !== 1) throw new Error(`${await problems.count()} open problems, not 1`);
      await row("Chapel Box").locator('[data-testid="device-count"]', { hasText: /^1$/ }).waitFor({ timeout: 5000 });
      await seen("alerts-acknowledged");
      await lines.filter({ hasText: "isn't connected" }).getByRole("button", { name: /^Undo/ }).click();
      await done.getByText("Acknowledged (1)").waitFor({ timeout: 5000 });
      if ((await problems.count()) !== 2) throw new Error("the undone alert isn't back");
    });
    await step("the filters: each kind of device on its own", async () => {
      const filters = page.getByTestId("device-filters");
      const pick = (name) => filters.getByRole("radio", { name: new RegExp(`^${name} `) }).click();
      const names = async () => (await page.getByTestId("site-device").locator(".st-strong").allTextContents()).join(", ");
      const all = await page.getByTestId("site-device").count();
      await filters.scrollIntoViewIfNeeded();
      let sum = 0;
      for (const [kind, has, not] of [["Servers", "Chapel Box", "Booth PC"], ["Computers", "Booth PC", "Chapel Box"], ["Screens", "Lobby Display", "Booth PC"]]) {
        await pick(kind);
        const shown = await names();
        if (!shown.includes(has) || shown.includes(not)) throw new Error(`${kind}: ${shown}`);
        sum += await page.getByTestId("site-device").count();
        await settle(300);
        await shot(`devices-${kind.toLowerCase()}`);
      }
      if (sum > all) throw new Error(`${sum} under the filters, ${all} in all`);
      await pick("All");
      if ((await page.getByTestId("site-device").count()) !== all) throw new Error("All doesn't show all");
      await settle(300);
      await shot("devices-all");
    });
    await step("Overview: a machine's alerts acknowledged in one go", async () => {
      await reopen("overview");
      const card = page.getByTestId("attention");
      const line = card.locator(".st-row").filter({ hasText: "Chapel Box has 2 problems." });
      await line.getByRole("button", { name: /^Acknowledge/ }).click();
      await card.getByText("Acknowledged (3)").click();
      if (await line.count()) throw new Error("Chapel Box still needs attention");
      await settle(300);
      await shot("alerts-overview");
      await ctl("site", { reset: true });
      await ctl("site", { local: true });
      await reopen("devices");
    });
    await step("problems: none", async () => {
      await open("Booth A");
      await panel.getByText("Nothing is wrong on this machine.").waitFor({ timeout: 5000 });
      await seen("faults-none");
    });
    await step("problems: a machine that is offline, a display with a warning", async () => {
      await open("Side Screen Node");
      await panel.getByText("is offline, so what is wrong there can't be read.").waitFor({ timeout: 5000 });
      await seen("faults-offline");
      await open("Lobby Display");
      await problems.first().waitFor({ timeout: 5000 });
      await seen("faults-display");
    });
    await step("problems: a server too old to say, one out of reach", async () => {
      await ctl("faults", { refuse: { fingerprint: "fp-chapel", status: 501 } });
      await reopen("devices");
      await open("Chapel Box");
      await panel.getByText("runs an older Vesper that can't say what is wrong").waitFor({ timeout: 5000 });
      await seen("faults-too-old");
      await ctl("faults", { refuse: { fingerprint: "fp-chapel", status: 503 } });
      await reopen("devices");
      await open("Chapel Box");
      await panel.getByText("can't be reached right now").waitFor({ timeout: 5000 });
      await seen("faults-out-of-reach");
      await go("overview");
    });
  } finally {
    await ctl("faults", { reset: true });
    await ctl("site", { reset: true });
  }
}
