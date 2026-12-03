// Shots of the web admin panel (`/admin`, see scripts/shots.mjs for `ctx`) on the stub's
// synthetic site, in a second tab: as the server machine's own browser (trusted local) every
// page of both groups, a confirmation on the Server machine page, the logs (this server's, the
// Launcher's, a machine's IDN Node snapshot); the setup wizard's two steps
// and its end; the setup held by another PC (Take over); a browser elsewhere (paired: the
// server's Uninstall disabled, Security locked at Operator PCs) and one that must pair. Then
// Oriel's own setup wizard (on connecting) and its Site page while another PC holds the setup.
const ctl = (url, area, body) => fetch(`${url}/api/v1/__stub/${area}`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, w, h, stub, shotOf, shot, settle, step }) {
  const admin = await page.context().newPage();
  await admin.setViewportSize({ width: w, height: h });
  admin.on("pageerror", (e) => console.error(`[${w}] admin page error: ${e.message}`));
  const quiet = async (ms = 500) => {
    await admin.waitForLoadState("networkidle").catch(() => {});
    await admin.waitForTimeout(ms);
    await admin.mouse.move(w - 5, h - 5);
  };
  const nav = async (id) => {
    await admin.getByTestId(`admin-nav-${id}`).click();
    await quiet(600);
  };
  try {
    await ctl(stub.url, "site", { reset: true });
    await ctl(stub.url, "admin", { reset: true });
    await ctl(stub.url, "site", { local: true });

    await step("admin: every page as the server machine", async () => {
      await admin.goto(`${stub.url}/admin`);
      await admin.getByTestId("admin-nav-security").waitFor({ timeout: 8000 });
      await quiet(800);
      await shotOf(admin, "admin-security");
      for (const id of ["pcs", "codes", "users", "codex", "updates", "machine", "outputs", "status", "machines", "logs"]) {
        await nav(id);
        if (id === "updates") await quiet(800);
        await shotOf(admin, `admin-${id}`);
      }
    });
    await step("admin: server machine, a confirmation", async () => {
      await nav("machine");
      await admin.getByTestId("machine-restart-vesper").click();
      await quiet(300);
      await shotOf(admin, "admin-machine-confirm");
      await admin.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
    });
    await step("admin: logs", async () => {
      await nav("logs");
      await admin.getByTestId("logs-choice").selectOption("launcher");
      await admin.getByTestId("log-text").waitFor({ timeout: 5000 });
      await quiet(300);
      await shotOf(admin, "admin-logs-launcher");
      const node = await admin.getByTestId("logs-choice").locator("option[value^='node:']").first().getAttribute("value");
      await admin.getByTestId("logs-choice").selectOption(node);
      await quiet(400);
      await admin.getByRole("button", { name: /node\.log/ }).first().click();
      await quiet(300);
      await shotOf(admin, "admin-logs-file");
    });

    await step("admin: setup wizard", async () => {
      await ctl(stub.url, "site", { setup: { setUp: false, youHold: true, holder: { name: "Booth A" } }, adminPasswordSet: false });
      await admin.goto(`${stub.url}/admin`);
      await admin.getByTestId("setup-library").waitFor({ timeout: 8000 });
      await quiet(500);
      await shotOf(admin, "admin-setup-library");
      await admin.getByTestId("setup-skip").click();
      await admin.getByTestId("setup-password").waitFor({ timeout: 5000 });
      await quiet(300);
      await shotOf(admin, "admin-setup-access");
      await admin.locator('input[aria-label="Admin password"]').fill("blue lantern");
      await admin.locator('input[aria-label="Admin password again"]').fill("blue lantern");
      await quiet(200);
      await shotOf(admin, "admin-setup-access-filled");
      await admin.getByRole("button", { name: "Finish setup" }).click();
      await admin.getByTestId("setup-done").waitFor({ timeout: 5000 }).catch(() => {});
      await quiet(300);
      await shotOf(admin, "admin-setup-done");
    });

    await step("admin: setup held by another PC", async () => {
      await ctl(stub.url, "site", { reset: true });
      await ctl(stub.url, "site", { setup: { setUp: false, youHold: false, holder: { pcId: "pc-1a2b3c4d5e6f7a8b", name: "Stage Laptop" } } });
      await stub.setMode("paired");
      await admin.goto(`${stub.url}/admin`);
      await admin.getByTestId("setup-held").waitFor({ timeout: 8000 });
      await quiet(500);
      await shotOf(admin, "admin-setup-held");
    });

    await step("admin: a browser elsewhere", async () => {
      await ctl(stub.url, "site", { reset: true });
      await admin.goto(`${stub.url}/admin/machine`);
      await admin.getByTestId("machine-uninstall-why").waitFor({ timeout: 8000 });
      await quiet(500);
      await shotOf(admin, "admin-machine-remote");
      await ctl(stub.url, "site", { access: "operatorPcs" });
      await admin.goto(`${stub.url}/admin/security`);
      await admin.getByTestId("site-window").waitFor({ timeout: 8000 });
      await quiet(500);
      await shotOf(admin, "admin-security-locked");
    });

    await step("admin: a browser that must pair", async () => {
      stub.setMode("unpaired");
      await admin.goto(`${stub.url}/admin`);
      await admin.getByTestId("admin-pair").waitFor({ timeout: 8000 });
      await quiet(300);
      await shotOf(admin, "admin-pair");
    });
  } finally {
    stub.setMode("local");
    await ctl(stub.url, "site", { reset: true });
    await ctl(stub.url, "admin", { reset: true });
    await admin.close();
  }

  // (Oriel's socket was dropped while the stub played other modes: let it come back.)
  await page.getByRole("button", { name: "Retry now" }).click({ timeout: 2000 }).catch(() => {});
  await settle(2500);

  // Oriel: the wizard as this PC comes to hold the setup (the stub says `siteChanged status`), then its Site page while
  // another PC holds it.
  await step("oriel: setup wizard", async () => {
    await ctl(stub.url, "site", { setup: { setUp: false, youHold: true, holder: { pcId: "6d6f636b-0000-4000-8000-000000000002", name: "Booth PC" } }, adminPasswordSet: false });
    await page.getByTestId("setup-wizard").waitFor({ timeout: 8000 });
    await settle(600);
    await shot("oriel-setup-wizard");
    await page.getByRole("button", { name: "Finish later" }).click();
    await settle(300);
  });
  await step("oriel: site page while another PC holds the setup", async () => {
    await ctl(stub.url, "site", { setup: { setUp: false, youHold: false, holder: { pcId: "pc-1a2b3c4d5e6f7a8b", name: "Stage Laptop" } } });
    await settle(400);
    await page.getByRole("navigation", { name: "Pages" }).getByRole("button", { name: "Site" }).click();
    await page.getByTestId("setup-held").waitFor({ timeout: 8000 });
    await page.getByTestId("site-tab-pcs").click();
    await settle(600);
    await page.mouse.move(w - 5, h - 5);
    await shot("oriel-site-setup-held");
    // (Back to the tab the Site page's own shots start on.)
    await page.getByTestId("site-tab-devices").click();
  });
  await ctl(stub.url, "site", { reset: true });
  await settle(500);
}
