// Shots of the Site page (see scripts/shots.mjs for `ctx`) on the synthetic two-box site of
// test/stub/routes/site.mjs: each tab (Devices with a device's services to restart, its logs
// and the Remove confirmation, a Vesper box relaying pairings (its Relay off / on), PCs (the
// rows with their app keys, two PCs waiting: approved with a role, a rename, the Remove
// confirmation), Pairing codes (the rolling code, a new one-time Admin code, cancelled), Join
// requests with a machine waiting, Codex with an
// export in progress and an import preview, Backups with a restore preview, also onto this box,
// Security, the site's name: invalid, editing, saved; at Operator PCs: this window locked,
// Unlock admin, unlocked, locked again; the admin password form), the unlock prompt on a 403 at
// access "operatorPcs", and the warning while the Site
// Manager runs without its admin panel (its port taken), and the warning after a start from
// damaged site settings (Open Security, Keep the access).
const ctl = (url, body) => fetch(`${url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, openPage, settle, shot, step, stub }) {
  await ctl(stub.url, { reset: true });
  try {
    await openPage("Site");
    await settle(500);
    await shot("page-site");
    const tab = async (id) => {
      await page.getByTestId(`site-tab-${id}`).click();
      await settle(400);
    };
    await step("site devices: restart a service", async () => {
      // The device's own row (the services row under it names the device too, and has a
      // Restart button per service).
      const row = page.getByTestId("site-devices").locator("tr", { hasText: "Lobby Display" }).first();
      await row.getByRole("button", { name: "Restart" }).click();
      await settle(300);
      await shot("site-devices-restart");
      await row.getByRole("button", { name: "Restart" }).click();
      await settle(200);
    });
    await step("site devices: the Codex a box shows", async () => {
      const row = page.getByTestId("site-devices").locator("tr", { hasText: "Chapel Box" }).first();
      await row.getByTestId("box-codex").waitFor({ timeout: 5000 });
      await row.scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-devices-box-codex");
    });
    await step("site devices: relays pairings", async () => {
      // Chapel Box, a Vesper box, relays pairings (the site's server marks Vesper boxes; an
      // output box like Lobby Display never is). An admin turns it off and on again by hand.
      const row = page.getByTestId("site-devices").locator("tr", { hasText: "Chapel Box" }).first();
      await row.getByText("Relays pairings").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-devices-relay");
      await row.getByRole("button", { name: "Relay off" }).click();
      await row.getByRole("button", { name: "Relay on" }).waitFor({ timeout: 5000 });
      await row.getByRole("button", { name: "Relay on" }).click();
      await row.getByRole("button", { name: "Relay off" }).waitFor({ timeout: 5000 });
      // Only a Vesper box is offered the toggle (M-6): never an output box.
      const lobby = page.getByTestId("site-devices").locator("tr", { hasText: "Lobby Display" }).first();
      if (await lobby.getByRole("button", { name: /^Relay/ }).count()) throw new Error("an output box is offered Relay on");
    });
    await step("site devices: logs and remove", async () => {
      const row = page.getByTestId("site-devices").locator("tr", { hasText: "Lobby Display" }).first();
      await row.getByRole("button", { name: "Logs" }).click();
      await settle(300);
      await page.getByRole("button", { name: /node\.log/ }).first().click();
      await settle(300);
      await shot("site-devices-logs");
      await row.getByRole("button", { name: "Remove from site" }).click();
      await settle(200);
      await shot("site-devices-remove");
    });
    await step("site pcs", async () => {
      await tab("pcs");
      await page.getByTestId("site-pc").first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-pcs");
    });
    await step("site pcs: approve with a role, rename, remove", async () => {
      // The Oriel PC waiting: approved as an Admin PC; its row appears.
      const waiting = page.getByTestId("pairing-request").filter({ hasText: "Youth Laptop" });
      await waiting.getByRole("combobox").selectOption("admin");
      await waiting.getByRole("button", { name: "Approve" }).click();
      await page.getByTestId("site-pc").filter({ hasText: "Youth Laptop" }).waitFor({ timeout: 5000 });
      const row = page.getByTestId("site-pc").filter({ hasText: "Stage Laptop" });
      await row.getByRole("button", { name: "Rename" }).click();
      // (The row's name is an input now: it no longer holds the name as text.)
      const name = page.getByTestId("site-pcs").getByRole("textbox", { name: "PC name" });
      await name.fill("Stage Left Laptop");
      await name.press("Enter");
      await page.getByTestId("site-pc").filter({ hasText: "Stage Left Laptop" }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-pcs-approved");
      await page.getByTestId("site-pc").filter({ hasText: "Office Browser" }).getByRole("button", { name: "Remove…" }).click();
      await settle(300);
      await shot("site-pcs-remove");
      await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
      await page.getByTestId("site-pc").filter({ hasText: "Office Browser" }).waitFor({ state: "detached", timeout: 5000 });
    });
    await step("site pairing codes", async () => {
      await tab("codes");
      await page.getByTestId("rolling-code").getByText("Operator", { exact: true }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-codes");
      await page.getByTestId("minted-codes").getByRole("button", { name: "Admin", exact: true }).click();
      await page.getByTestId("minted-code-new").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-codes-new");
      await page.getByTestId("minted-code-new").getByRole("button", { name: "Cancel code" }).click();
      await page.getByTestId("minted-code-new").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("site join requests", async () => {
      await tab("join");
      await shot("site-join");
    });
    await step("site codex", async () => {
      await tab("codex");
      await shot("site-codex");
      await ctl(stub.url, { exportDelay: 4000 });
      const card = page.getByTestId("export-card");
      await card.locator('input[type="password"]').nth(0).fill("blue lantern 42");
      await card.locator('input[type="password"]').nth(1).fill("blue lantern 42");
      await card.locator('input[type="checkbox"]').check();
      await card.getByRole("button", { name: "Download export" }).click();
      await settle(400);
      await shot("site-codex-exporting");
      await settle(4000);
      await ctl(stub.url, { exportDelay: 0 });
    });
    await step("site import preview", async () => {
      await page.getByTestId("import-file").setInputFiles({ name: "vesper-codex-2026-11-22.vcodex", mimeType: "application/octet-stream", buffer: Buffer.from("VCODEX stub file") });
      await settle(400);
      const card = page.getByTestId("import-card");
      await card.locator('input[type="password"]').fill("blue lantern 42");
      await card.getByRole("button", { name: "Open" }).click();
      await settle(400);
      await card.scrollIntoViewIfNeeded();
      await shot("site-codex-import");
      await card.getByRole("button", { name: "Cancel" }).click();
      await settle(200);
    });
    await step("site backups and a restore preview", async () => {
      await tab("backups");
      await page.getByTestId("backup-sets").locator("tr", { hasText: "Chapel Box" }).getByRole("button", { name: "Restore…" }).click();
      await settle(500);
      await shot("site-backups-restore");
    });
    await step("site restore onto this box (a replacement)", async () => {
      // The preview follows the box restored onto (R1-2): this box's own changes.
      await page.getByTestId("restore-target").selectOption({ index: 1 });
      await page.getByText("1 output binding removed", { exact: false }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-backups-restore-onto");
    });
    await step("site security", async () => {
      await tab("security");
      await shot("site-security");
    });
    await step("site name", async () => {
      // Not set yet: the server's name, with the note. Typed, checked, saved: the toolbar shows it.
      const card = page.getByTestId("site-name");
      const input = card.getByRole("textbox", { name: "Site name" });
      await input.fill("Line one\tand a tab");
      await settle(200);
      await shot("site-name-invalid");
      await input.fill("Grace Fellowship");
      await settle(200);
      await shot("site-name-editing");
      await card.getByRole("button", { name: "Save name" }).click();
      await page.getByTestId("site-summary").getByText("Grace Fellowship").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-name-saved");
    });
    await step("site security: unlock admin in this window", async () => {
      await ctl(stub.url, { access: "operatorPcs" });
      await openPage("Library");
      await openPage("Site");
      await tab("security");
      const card = page.getByTestId("site-window");
      await card.getByRole("button", { name: "Unlock admin…" }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-security-locked");
      await card.getByRole("button", { name: "Unlock admin…" }).click();
      const dialog = page.getByRole("dialog");
      await dialog.locator('input[type="password"]').fill("wrong password");
      await dialog.getByRole("button", { name: "Unlock" }).click();
      await dialog.getByText("Wrong admin password").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-unlock-wrong");
      await dialog.locator('input[type="password"]').fill("correct horse");
      await dialog.getByRole("button", { name: "Unlock" }).click();
      await card.getByText("Admin is unlocked in this window", { exact: false }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-security-unlocked");
    });
    await step("site security: the admin password form", async () => {
      const card = page.getByTestId("admin-password");
      await card.getByRole("button", { name: "Change admin password…" }).click();
      await card.locator('input[type="password"]').nth(1).fill("new lantern");
      await card.locator('input[type="password"]').nth(2).fill("new lanterns");
      await settle(200);
      await shot("site-admin-password");
      await card.getByRole("button", { name: "Cancel" }).click();
      // Lock: this window acts as the Operator PC again.
      await page.getByTestId("site-window").getByRole("button", { name: "Lock" }).click();
      await page.getByTestId("site-window").getByRole("button", { name: "Unlock admin…" }).waitFor({ timeout: 5000 });
    });
    await step("site unlock prompt", async () => {
      await ctl(stub.url, { access: "operatorPcs" });
      await page.getByRole("button", { name: "New code" }).click();
      await settle(400);
      await shot("site-unlock");
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
      await settle(200);
    });
    await step("site join mode after a cancelled unlock", async () => {
      // The radios show the site's mode again (A16-10).
      await tab("join");
      await page.getByRole("radio", { name: "Approval only" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
      await settle(400);
      if (!(await page.getByRole("radio", { name: "Site code or approval" }).isChecked())) throw new Error("the join mode radios show a mode the site doesn't use");
    });
    await tab("devices");
    await step("site running without its admin panel", async () => {
      await ctl(stub.url, { access: "open", apiError: "Address already in use (os error 98) (API port 29202)" });
      await openPage("Library");
      await openPage("Site");
      await page.getByTestId("site-api-error").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-api-error");
      await ctl(stub.url, { apiError: null });
    });
    await step("site started from damaged settings", async () => {
      // A paired computer that only views: the warning, with the way to Security.
      await ctl(stub.url, { access: "users", settingsDamaged: true });
      await openPage("Library");
      await openPage("Site");
      await page.getByTestId("site-settings-damaged").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-settings-damaged");
      await page.getByTestId("site-settings-damaged").getByRole("button", { name: "Open Security" }).click();
      await page.getByTestId("site-keep-access").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-settings-damaged-security");
      // An admin keeps the access: the warning goes.
      await ctl(stub.url, { access: "open", settingsDamaged: true });
      await openPage("Library");
      await openPage("Site");
      await page.getByTestId("site-keep-access").getByRole("button", { name: "Keep Open" }).click();
      await page.getByTestId("site-settings-damaged").waitFor({ state: "detached", timeout: 5000 });
      await settle(300);
      await shot("site-settings-damaged-cleared");
    });
  } finally {
    await ctl(stub.url, { reset: true });
  }
}
