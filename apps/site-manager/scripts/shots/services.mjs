// Shots of a Vesper server's services under Devices (see scripts/shots.mjs for `ctx`) on the
// synthetic servers of apps/oriel/test/stub/routes/services.mjs: this server's, opened from
// Overview (running, off, locked, in use); turning one off that is in use (who uses it, then what
// stops; Cancel has the focus), one nobody uses, one somebody opened in between; turning it on
// without a question; Chapel Box's (one that crashed, the library its Codex shows); a server out
// of reach; Core restarted (this server is away for a few seconds, without an error); an
// operator, who only sees them; the one panel with the rest of the server under it; a server
// without a device in the site (its card has them), and one that hasn't joined it.
export default async function ({ page, stub, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true, local: true });
  await ctl("site", { local: true });
  await ctl("services", { reset: true });
  const row = (name) => page.getByTestId("site-device").filter({ hasText: name });
  const panel = page.getByTestId("services-panel");
  const line = (id) => panel.locator(`tr[data-service="${id}"]`);
  const dialog = page.getByRole("dialog");
  const open = async (name) => {
    await row(name).getByRole("button", { name: "Details" }).click();
    if (await panel.count()) throw new Error("the services are open before anyone asked");
    await settle(300);
    await shot(`services-programs-${name.split(" ")[0].toLowerCase()}`);
    await page.getByTestId("machine-apps").getByRole("button", { name: "Services" }).click();
    await line("core").waitFor({ timeout: 5000 });
    await panel.scrollIntoViewIfNeeded();
    await settle(300);
  };
  /** Enter does what has the focus: it must be Cancel. */
  const cancelIsDefault = async () => {
    const focused = await page.evaluate(() => document.activeElement?.textContent?.trim());
    if (focused !== "Cancel") throw new Error(`the focus is on "${focused}", not Cancel`);
  };
  try {
    await step("services: from Overview", async () => {
      await go("overview");
      await shot("services-overview");
      await page.getByRole("button", { name: "Open this server's services in Devices" }).click();
      await line("core").waitFor({ timeout: 5000 });
      if ((await row("Booth A").getByRole("button", { name: "Details" }).getAttribute("aria-expanded")) !== "true") throw new Error("this server's row isn't the open one");
      await settle(300);
      await shot("services-own");
      if (!(await line("core").getByText("The core always runs").isVisible())) throw new Error("Core doesn't say why it always runs");
      if (await line("codex").getByRole("button", { name: "Restart" }).count()) throw new Error("the Codex offers Restart");
      if (await line("core").getByRole("switch").count()) throw new Error("Core has a switch");
    });
    await step("services: turn off one in use, both steps", async () => {
      await line("cantor").getByRole("switch").click();
      await dialog.getByText("Cantor | Live on Sound PC").waitFor({ timeout: 5000 });
      await settle(200);
      await cancelIsDefault();
      await shot("services-off-1-in-use");
      await dialog.getByRole("button", { name: "Turn off anyway" }).click();
      await dialog.getByRole("button", { name: "Turn off Cantor" }).waitFor({ timeout: 5000 });
      await settle(200);
      await cancelIsDefault();
      await shot("services-off-2-last");
      await dialog.getByRole("button", { name: "Cancel" }).click();
      await dialog.waitFor({ state: "detached", timeout: 5000 });
      if ((await line("cantor").getByRole("switch").getAttribute("aria-checked")) !== "true") throw new Error("cancelled, but the switch is off");
      await line("cantor").getByRole("switch").click();
      await dialog.getByRole("button", { name: "Turn off anyway" }).click();
      await dialog.getByRole("button", { name: "Turn off Cantor" }).click();
      await page.waitForTimeout(100);
      await shot("services-turning-off");
      await line("cantor").getByText("Off", { exact: true }).waitFor({ timeout: 5000 });
      await settle(200);
      await shot("services-off");
    });
    await step("services: turn on, no question; then off, asked once", async () => {
      await line("cantor").getByRole("switch").click();
      await line("cantor").getByText("Running", { exact: true }).waitFor({ timeout: 5000 });
      await line("cantor").getByRole("switch").click();
      await dialog.getByText("Nobody is using it now.", { exact: false }).waitFor({ timeout: 5000 });
      await settle(200);
      await cancelIsDefault();
      await shot("services-off-free");
      await dialog.getByRole("button", { name: "Cancel" }).click();
    });
    await step("services: somebody came in between", async () => {
      await ctl("services", { comes: { fingerprint: "fp-booth", id: "cantor", text: "Cantor | Live on Stage Laptop" } });
      await line("cantor").getByRole("button", { name: "Restart" }).click();
      await dialog.getByRole("button", { name: "Restart", exact: true }).click();
      await dialog.getByText("Cantor | Live on Stage Laptop").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("services-came-between");
      await dialog.getByRole("button", { name: "Restart anyway" }).click();
      await dialog.getByText("Cantor stops for a few seconds and starts again.", { exact: false }).waitFor({ timeout: 5000 });
      await settle(200);
      await shot("services-restart-2-last");
      await dialog.getByRole("button", { name: "Restart Cantor" }).click();
      await dialog.waitFor({ state: "detached", timeout: 5000 });
    });
    await step("services: Core restarted, no error meanwhile", async () => {
      await line("core").getByRole("button", { name: "Restart" }).click();
      await dialog.getByRole("button", { name: "Restart", exact: true }).click();
      await page.getByTestId("services-restarting").waitFor({ timeout: 5000 });
      stub.setMode("down");
      await page.waitForTimeout(6000);
      await shot("services-core-restarting");
      const errors = await page.locator('.st-problem, [data-testid="services-away"], [role="alert"]').allTextContents();
      if (errors.length) throw new Error(`errors while Core restarts: ${errors.join(" / ")}`);
      if (await line("screens").getByRole("switch").isEnabled()) throw new Error("a server that restarts can be switched");
      stub.setMode("local");
      await page.getByTestId("services-restarting").waitFor({ state: "detached", timeout: 5000 });
      await line("core").getByText("Running", { exact: true }).waitFor({ timeout: 5000 });
      if (!(await line("screens").getByRole("switch").isEnabled())) throw new Error("the switches stay grey after the restart");
      await settle(300);
      const left = await page.locator(".st-problem").allTextContents();
      if (left.length) throw new Error(`errors left after Core's restart: ${left.join(" / ")}`);
      await shot("services-core-back");
    });
    await step("services: another server, one crashed, its library", async () => {
      await open("Chapel Box");
      await panel.getByTestId("box-codex").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("services-box");
      await panel.getByTestId("box-codex").getByRole("combobox").waitFor({ timeout: 5000 });
    });
    await step("services: out of reach", async () => {
      await ctl("services", { away: "fp-chapel" });
      await page.getByTestId("services-away").waitFor({ timeout: 8000 });
      if (await line("screens").getByRole("switch").isEnabled()) throw new Error("a server out of reach can be switched");
      await settle(300);
      await shot("services-away");
      await ctl("services", { away: null });
    });
    await step("services: one panel with everything about the server", async () => {
      if (await row("Chapel Box").getByRole("button", { name: "Services" }).count()) throw new Error("a server's row has a Services button beside Details");
      const all = page.getByTestId("device-details");
      for (const id of ["machine-problems", "services-panel", "machine-device"]) if ((await all.getByTestId(id).count()) !== 1) throw new Error(`${id} isn't in the server's panel once`);
      await all.getByRole("button", { name: "Remove from site…" }).scrollIntoViewIfNeeded();
      await settle(300);
      await shot("services-rest");
      const lobby = row("Lobby Display");
      if (await lobby.getByRole("button", { name: "Services" }).count()) throw new Error("a display box offers Services");
      if (!(await lobby.getByRole("button", { name: "Details" }).count())) throw new Error("a display box has no Details");
    });
    await step("services: an operator only sees them", async () => {
      await ctl("site", { access: "operatorPcs", local: false });
      await reopen("devices");
      await open("Booth A");
      if (await line("screens").getByRole("switch").isEnabled()) throw new Error("an operator can switch a service");
      await shot("services-operator");
    });
    await step("services: a server without a device of its own", async () => {
      await ctl("services", { reset: true });
      await ctl("site", { reset: true });
      await ctl("site", { local: true, ownNode: false });
      await ctl("updates", { without: "m-booth" });
      await reopen("devices");
      if (await row("Booth A").count()) throw new Error("this server has a row");
      const card = page.getByTestId("this-vesper");
      await card.getByRole("button", { name: "Services" }).click();
      await card.locator('tr[data-service="core"]').waitFor({ timeout: 5000 });
      await card.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("services-no-row");
    });
    await step("services: a server that hasn't joined the site", async () => {
      await ctl("updates", { newServer: "Youth Box" });
      await reopen("devices");
      await row("Youth Box").getByRole("button", { name: "Details" }).click();
      await page.getByTestId("services-not-joined").waitFor({ timeout: 5000 });
      await page.getByTestId("services-not-joined").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("services-not-joined");
    });
  } finally {
    stub.setMode("local");
    await ctl("updates", { reset: true });
    await ctl("services", { reset: true });
    await ctl("site", { reset: true });
  }
}
