// Shots of every page of Vesper Site Manager (see scripts/shots.mjs for `ctx`) on the stub's
// synthetic site, as the server machine's own browser (trusted local); a display machine's
// upkeep under Devices; a confirmation on the Server Status page; the logs (this server's, the
// Launcher's, a machine's IDN Node snapshot); the setup wizard and its end; the setup held by
// another PC (Take over); a browser elsewhere (the server's Uninstall disabled, Security locked
// at Operator PCs), one that must pair, and a server that doesn't answer.
export const PAGES = ["overview", "devices", "users", "security", "codex", "collections", "backups", "cloud", "machine", "remote", "outputs", "logs"];

export default async function ({ page, stub, ctl, settle, shot, step, go, reopen }) {
  for (const id of PAGES) {
    await step(`page ${id}`, async () => {
      await go(id);
      await settle(id === "devices" || id === "machine" ? 900 : 400);
      await shot(`page-${id}`);
    });
  }
  await step("overview: a service crashed", async () => {
    await ctl("services", { set: { id: "cantor", state: "down", restarts: 1, problem: "It ended by signal 11 (crashed)" } });
    await go("devices");
    await go("overview");
    await page.getByTestId("services").getByText("Crashed, starting again").waitFor({ timeout: 5000 });
    const names = (await page.getByTestId("services").locator("li > span:first-child").allTextContents()).join(", ");
    if (names !== "Screens, Cantor, Transept, Codex, Core") throw new Error(`Overview's services: ${names}`);
    await shot("overview-crashed");
    await ctl("services", { reset: true });
  });
  await step("collections: a new one, a delete asked", async () => {
    await go("collections");
    await page.getByRole("button", { name: /^New collection/ }).click();
    await settle(300);
    await shot("collections-new");
    await page.keyboard.press("Escape");
    await settle(200);
    await page.getByTestId("collections").getByText("Main Hall").click();
    await settle(300);
    await shot("collections-one");
    await page.getByRole("button", { name: /^Delete/ }).first().click();
    await settle(300);
    await shot("collections-delete");
    await page.keyboard.press("Escape");
  });
  await step("devices: a display machine's upkeep", async () => {
    await ctl("mosaic", { neverReached: true });
    await reopen("devices");
    await page.getByTestId("site-device").filter({ hasText: "Lobby Display" }).getByRole("button", { name: /^(Services|Details)$/ }).click();
    await page.getByRole("button", { name: "Display machine" }).first().click();
    await settle(900);
    await page.getByRole("button", { name: "Display machine" }).first().scrollIntoViewIfNeeded();
    await shot("devices-display");
    await page.getByTestId("displays-not-reached").scrollIntoViewIfNeeded();
    await settle(200);
    await shot("devices-displays-not-reached");
  });
  await step("codex: a server that shows another server's Codex, off site", async () => {
    await ctl("library", { role: "showBox", codexBox: { serverId: "codex-hub", name: "Codex Hub", addresses: ["http://127.0.0.1:5998"] }, offSite: true });
    await reopen("codex");
    await page.getByTestId("codex-via").waitFor({ timeout: 5000 });
    await shot("codex-off-site");
    await ctl("library", { role: "normal" });
    await reopen("machine");
  });
  await step("server machine: a confirmation", async () => {
    await go("machine");
    await page.getByTestId("machine-restart-vesper").click();
    await settle(300);
    await shot("machine-confirm");
    await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  });
  await step("logs", async () => {
    await go("logs");
    await page.getByTestId("logs-choice").selectOption("launcher");
    await page.getByTestId("log-text").waitFor({ timeout: 5000 });
    await settle(300);
    await shot("logs-launcher");
    const node = await page.getByTestId("logs-choice").locator("option[value^='node:']").first().getAttribute("value");
    await page.getByTestId("logs-choice").selectOption(node);
    await settle(400);
    await page.getByRole("button", { name: /node\.log/ }).first().click();
    await settle(300);
    await shot("logs-file");
  });

  await step("setup wizard", async () => {
    await ctl("site", { setup: { setUp: false, youHold: true, holder: { name: "Booth A" } }, adminPasswordSet: false });
    await page.goto(`${stub.url}/`);
    await page.reload();
    await page.getByTestId("setup-library").waitFor({ timeout: 8000 });
    await settle(500);
    await shot("setup-library");
    await page.getByTestId("setup-skip").click();
    await page.getByTestId("setup-password").waitFor({ timeout: 5000 });
    await settle(300);
    await shot("setup-access");
    await page.locator('input[aria-label="Admin password"]').fill("blue lantern");
    await page.locator('input[aria-label="Admin password again"]').fill("blue lantern");
    await settle(200);
    await shot("setup-access-filled");
    await page.getByRole("button", { name: "Finish setup" }).click();
    await page.getByTestId("nav-setup").waitFor({ state: "detached", timeout: 5000 });
    await settle(300);
    await shot("setup-done");
  });
  await step("setup held by another PC", async () => {
    await ctl("site", { reset: true });
    await ctl("site", { setup: { setUp: false, youHold: false, holder: { pcId: "pc-1a2b3c4d5e6f7a8b", name: "Stage Laptop" } } });
    stub.setMode("paired");
    await page.goto(`${stub.url}/`);
    await page.reload();
    await page.getByTestId("setup-held").waitFor({ timeout: 8000 });
    await settle(500);
    await shot("setup-held");
  });
  await step("a browser elsewhere", async () => {
    await ctl("site", { reset: true });
    await reopen("machine");
    await page.getByTestId("machine-uninstall-why").waitFor({ timeout: 8000 });
    await settle(500);
    await shot("machine-remote");
    await ctl("site", { access: "operatorPcs" });
    await reopen("security");
    await page.getByTestId("site-window").waitFor({ timeout: 8000 });
    await settle(500);
    await shot("security-locked");
  });
  await step("a browser that must pair", async () => {
    stub.setMode("unpaired");
    await page.reload();
    await page.getByTestId("pair").waitFor({ timeout: 8000 });
    await settle(300);
    await shot("pair");
  });
  await step("the server doesn't answer", async () => {
    stub.setMode("down");
    await page.reload();
    await page.getByTestId("unreachable").waitFor({ timeout: 15000 });
    await settle(300);
    await shot("unreachable");
  });
}
