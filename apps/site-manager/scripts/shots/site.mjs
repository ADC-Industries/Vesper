// Shots of the site's pages (see scripts/shots.mjs for `ctx`) on the synthetic two-box site of
// apps/oriel/test/stub/routes/site.mjs: each page (Devices with a device's details: its services to restart, its logs, a Vesper box
// relaying pairings (its Relay off / on), a rename and the Remove confirmation; Add a device
// with devices waiting, one approved with a role, a new one-time Admin code, cancelled, and
// the other ways opened; Codex with an
// export in progress and an import preview, Backups with a restore preview, also onto this box,
// Security, the site's name: invalid, editing, saved; at Operator PCs: this window locked,
// Unlock admin, unlocked, locked again; the admin password form), the unlock prompt on a 403 at
// access "operatorPcs", and the warning while the Site
// Manager runs without its API (its port taken), and the warning after a start from
// damaged site settings (Open Security, Keep the access); Remote access (off, on with DDNS, the
// CGNAT warning, the Cloudflare tunnel, editing with what is missing, applied with the link
// restarting, read-only).
export default async function ({ page, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true });
  try {
    await settle(500);
    await shot("site-devices");
    const row = (name) => page.getByTestId("site-device").filter({ hasText: name });
    const panel = page.getByTestId("device-details");
    /** Opens a device's details (the others close). */
    const details = async (name) => {
      const b = row(name).getByRole("button", { name: /^(Services|Details)$/ });
      if ((await b.getAttribute("aria-expanded")) !== "true") await b.click();
      await panel.waitFor({ timeout: 5000 });
    };
    const other = page.getByTestId("add-other");
    const openAdd = async () => {
      if (!(await page.getByTestId("add-device").count())) await page.getByRole("button", { name: "Add a device", exact: true }).click();
      await page.getByTestId("rolling-code").waitFor({ timeout: 5000 });
    };
    const openOther = async () => {
      await openAdd();
      if (!(await other.evaluate((d) => d.open))) await other.locator("summary").click();
    };
    await step("site devices: restart a service", async () => {
      await details("Lobby Display");
      const line = panel.getByTestId("machine-device");
      await line.getByRole("button", { name: "Restart" }).first().click();
      await panel.getByTestId("device-services").waitFor({ timeout: 5000 });
      await panel.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-devices-restart");
      await line.getByRole("button", { name: "Restart" }).first().click();
      await settle(200);
      // Only a Vesper box is offered the relay toggle (M-6): never an output box.
      if (await panel.getByRole("button", { name: /^Relay/ }).count()) throw new Error("an output box is offered Relay on");
    });
    await step("site devices: logs and remove", async () => {
      await panel.getByRole("button", { name: "Logs" }).click();
      await settle(300);
      await page.getByRole("button", { name: /node\.log/ }).first().click();
      await settle(300);
      await shot("site-devices-logs");
      await panel.getByRole("button", { name: "Remove from site…" }).click();
      await settle(200);
      await shot("site-devices-remove");
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
    });
    await step("site devices: a Vesper box: its relay, its programs", async () => {
      await details("Chapel Box");
      if (await panel.getByTestId("machine-device").getByRole("button", { name: "Restart" }).count()) throw new Error("a Vesper server's own report offers Restart (its services have it)");
      await panel.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-devices-vesper-box");
      // Chapel Box relays pairings (the site's server marks Vesper boxes). An admin turns it
      // off and on again by hand.
      await panel.getByRole("button", { name: "Relay off" }).click();
      await panel.getByRole("button", { name: "Relay on" }).waitFor({ timeout: 5000 });
      await panel.getByRole("button", { name: "Relay on" }).click();
      await panel.getByRole("button", { name: "Relay off" }).waitFor({ timeout: 5000 });
    });
    await step("site devices: rename, remove a computer", async () => {
      await details("Stage Laptop");
      await panel.getByRole("button", { name: "Rename" }).click();
      const name = page.getByRole("textbox", { name: "Device name" });
      await settle(200);
      await shot("site-devices-rename");
      await name.fill("Stage Left Laptop");
      await name.press("Enter");
      await row("Stage Left Laptop").waitFor({ timeout: 5000 });
      await details("Office Browser");
      await panel.getByRole("button", { name: "Remove from site…" }).click();
      await settle(300);
      await shot("site-devices-remove-computer");
      await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
      await row("Office Browser").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("site add a device: approve with a role", async () => {
      await page.locator(".st-head").first().scrollIntoViewIfNeeded();
      await openAdd();
      await settle(300);
      await shot("site-add");
      const waiting = page.getByTestId("pairing-request").filter({ hasText: "Youth Laptop" });
      await waiting.getByRole("combobox").selectOption("admin");
      await waiting.getByRole("button", { name: "Approve" }).click();
      await waiting.waitFor({ state: "detached", timeout: 5000 });
      await row("Youth Laptop").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-devices-approved");
    });
    await step("site add a device: a one-time Admin code", async () => {
      await openAdd();
      await page.getByTestId("minted-codes").getByRole("button", { name: "New Admin code" }).click();
      await page.getByTestId("minted-code-new").waitFor({ timeout: 5000 });
      await page.getByTestId("minted-codes").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-add-new-code");
      await page.getByTestId("minted-code-new").getByRole("button", { name: "Cancel code" }).click();
      await page.getByTestId("minted-code-new").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("site add a device: the other ways", async () => {
      await openOther();
      await page.getByTestId("other-equipment").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-add-other");
    });
    await step("site codex", async () => {
      await go("codex");
      await shot("site-codex");
      // Media off site: whose media library the site offers over its link.
      const lib = page.getByTestId("link-library");
      await lib.waitFor({ timeout: 5000 });
      await lib.scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-codex-link-library");
      await lib.getByRole("combobox").selectOption("c0c1c2c3-2222-4222-8333-944455566677");
      await lib.getByText("Chapel Box's media library").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-codex-link-library-box");
      await lib.getByRole("combobox").selectOption("");
      await page.locator(".st-head").first().scrollIntoViewIfNeeded();
      await ctl("site", { exportDelay: 4000 });
      const card = page.getByTestId("export-card");
      await card.locator('input[type="password"]').nth(0).fill("blue lantern 42");
      await card.locator('input[type="password"]').nth(1).fill("blue lantern 42");
      await card.locator('input[type="checkbox"]').check();
      await card.getByRole("button", { name: "Download export" }).click();
      await settle(400);
      await shot("site-codex-exporting");
      await settle(4000);
      await ctl("site", { exportDelay: 0 });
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
      await go("backups");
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
      await go("security");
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
      await page.getByTestId("site").getByText("Grace Fellowship").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-name-saved");
    });
    await step("site security: unlock admin in this window", async () => {
      await ctl("site", { access: "operatorPcs" });
      await reopen("security");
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
      await ctl("site", { access: "operatorPcs" });
      await reopen("devices");
      await openOther();
      await page.getByRole("button", { name: "New code" }).click();
      await settle(400);
      await shot("site-unlock");
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
      await settle(200);
    });
    await step("site: a forgotten admin password, on the server's own PC", async () => {
      await openOther();
      await page.getByRole("button", { name: "New code" }).click();
      await page.getByRole("button", { name: "reset it here" }).click();
      await page.getByText("Reset the admin password").waitFor({ timeout: 5000 });
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
      // The server machine itself: reset without the old one.
      await ctl("site", { access: "operatorPcs", local: true });
      await reopen("security");
      const card = page.getByTestId("admin-password");
      const forgot = card.getByRole("button", { name: "Forgot it? Reset…" });
      await forgot.waitFor({ timeout: 5000 });
      await card.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-security-forgot");
      await forgot.click();
      const dialog = page.getByRole("dialog");
      await dialog.locator('input[type="password"]').nth(0).fill("new lantern");
      await dialog.locator('input[type="password"]').nth(1).fill("new lantern");
      await settle(200);
      await shot("site-password-reset");
      await dialog.getByRole("button", { name: "Reset password" }).click();
      await page.getByText("The admin password was reset").waitFor({ timeout: 5000 });
      await ctl("site", { access: "operatorPcs", local: false });
      await reopen("devices");
    });
    await step("site join mode after a cancelled unlock", async () => {
      // The radios show the site's mode again (A16-10).
      await go("devices");
      await openOther();
      await page.getByRole("radio", { name: "Approval only" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
      await settle(400);
      if (!(await page.getByRole("radio", { name: "Site code or approval" }).isChecked())) throw new Error("the join mode radios show a mode the site doesn't use");
    });
    await go("devices");
    await step("site running without its API", async () => {
      await ctl("site", { access: "open", apiError: "Address already in use (os error 98) (API port 29202)" });
      await reopen("devices");
      await page.getByTestId("api-error").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("api-error");
      await ctl("site", { apiError: null });
    });
    await step("site started from damaged settings", async () => {
      // A paired computer that only views: the warning, with the way to Security.
      await ctl("site", { access: "users", settingsDamaged: true });
      await reopen("devices");
      await page.getByTestId("settings-damaged").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("settings-damaged");
      await page.getByTestId("settings-damaged").getByRole("button", { name: "Open Security" }).click();
      await page.getByTestId("site-keep-access").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-settings-damaged-security");
      // An admin keeps the access: the warning goes.
      await ctl("site", { access: "open", settingsDamaged: true });
      await reopen("security");
      await page.getByTestId("site-keep-access").getByRole("button", { name: "Keep Open" }).click();
      await page.getByTestId("settings-damaged").waitFor({ state: "detached", timeout: 5000 });
      await settle(300);
      await shot("site-settings-damaged-cleared");
    });
    await step("site without an admin user", async () => {
      await ctl("site", { access: "users", settingsDamaged: false, noAdminUser: true });
      await reopen("devices");
      await page.getByTestId("settings-damaged").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-no-admin-user");
      await ctl("site", { access: "open", noAdminUser: false });
    });
    await step("site remote access: off (the LAN link runs), DDNS, CGNAT, tunnel, editing, read-only", async () => {
      // The site's server only (its Site Manager runs here: the stub's does).
      await ctl("site", { access: "open", settingsDamaged: false, remote: "off" });
      await reopen("remote");
      const status = page.getByTestId("remote-status");
      await status.getByTestId("remote-off").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-remote-off");
      // On with DuckDNS, the router asked (UPnP mapped it), machines linked from outside.
      await ctl("site", { remote: "ddns" });
      await page.getByTestId("remote-outside").getByText("2 machines linked from outside").waitFor({ timeout: 5000 });
      await page.getByTestId("remote-reach").getByText("On the fast path").first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-remote-ddns");
      await page.getByTestId("remote-ddns").scrollIntoViewIfNeeded();
      await page.getByTestId("remote-ddns-state").getByText("Updated 7 minutes ago").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-remote-ddns-card");
      // Forwarded by hand: the ordered list (a name, then `*:port`), with its hint; then moved.
      await ctl("site", { remote: "forwarded" });
      const router = page.getByTestId("remote-router");
      await router.getByTestId("remote-forwarded").locator("input").nth(1).waitFor({ timeout: 5000 });
      await router.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-forwarded");
      await router.getByRole("button", { name: "Move *:29206 up" }).click();
      if ((await router.locator("#ra-fwd-0").inputValue()) !== "*:29206") throw new Error("the forwarded address didn't move up");
      await router.getByRole("button", { name: "Add forwarded address" }).click();
      await router.locator("#ra-fwd-2").fill("*:0");
      await router.getByText("isn't host:port or *:port").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-remote-forwarded-edit");
      await page.getByTestId("remote-apply").getByRole("button", { name: "Revert" }).click();
      // Behind carrier-grade NAT: the warning in plain words.
      await ctl("site", { remote: "cgnat" });
      await page.getByTestId("remote-cgnat").waitFor({ timeout: 5000 });
      await page.getByTestId("remote-cgnat").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-cgnat");
      // The Cloudflare tunnel (a token tunnel), its address filled in.
      await ctl("site", { remote: "tunnel" });
      await page.getByTestId("remote-urls").getByText("From the tunnel").waitFor({ timeout: 5000 });
      await page.getByTestId("remote-urls").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-tunnel");
      await page.getByTestId("remote-tunnel").scrollIntoViewIfNeeded();
      await page.getByTestId("remote-tunnel-state").getByText("Connected", { exact: false }).waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-remote-tunnel-card");
      await page.getByTestId("remote-media").scrollIntoViewIfNeeded();
      await page.getByTestId("remote-media-state").getByText("Not running", { exact: false }).waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-remote-media");
      // Editing: DuckDNS chosen, what is missing shown; then filled in and applied.
      await ctl("site", { remote: "off" });
      await status.getByTestId("remote-off").waitFor({ timeout: 5000 });
      await page.getByRole("combobox", { name: "DDNS provider" }).selectOption("duckdns");
      await page.getByTestId("remote-ddns").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-edit-missing");
      const apply = page.getByTestId("remote-apply").getByRole("button", { name: "Apply" });
      if (await apply.isEnabled()) throw new Error("Apply is offered with DDNS names and token missing");
      await page.locator("#ra-hosts").fill("grace-chapel-test.duckdns.org");
      await page.locator("#ra-ddns-token").fill("synthetic-token");
      await page.getByTestId("remote-urls").getByRole("button", { name: "Add idn://grace-chapel-test.duckdns.org:29206" }).click();
      await settle(300);
      await shot("site-remote-edit-ready");
      await apply.click();
      await page.getByTestId("ra-ddns-token-state").getByText("Token: set").waitFor({ timeout: 5000 });
      // A new public address restarts the site's link (the answer says `restarting`): shown as
      // restarting, not as a problem, until a read after it shows the link back.
      await status.getByTestId("remote-link").getByText("Restarting the site's link…").waitFor({ timeout: 5000 });
      await page.getByTestId("remote-status").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-restarting");
      await status.getByTestId("remote-link").getByText("Running", { exact: true }).waitFor({ timeout: 20000 });
      await page.getByTestId("remote-status").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-remote-applied");
      // An Operator PC: read only, with Unlock admin.
      await ctl("site", { access: "operatorPcs", remote: "ddns" });
      await reopen("remote");
      await page.getByTestId("remote-readonly").waitFor({ timeout: 5000 });
      if (await page.getByTestId("remote-apply").count()) throw new Error("an Operator PC is offered Apply");
      await settle(300);
      await shot("site-remote-readonly");
    });
  } finally {
    await ctl("site", { reset: true });
  }
}
