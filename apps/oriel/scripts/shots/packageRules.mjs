// Shots of Settings ▸ Backup & import (see scripts/shots.mjs for `ctx`; the stub's
// routes/packages.mjs keeps the rules): as the site's admin (the stub's open access) with the
// defaults, then Back Up Codex made admin-only; then as a site viewer (the stub's `users` access,
// nobody signed in as an admin): the choices disabled with why, and the Oriel menu's Export pane
// with Back Up Codex… disabled. Everything is set back afterwards.
const site = (url, body) => fetch(`${url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify(body) });
const rules = (url, body) => fetch(`${url}/api/v1/codex/package-settings`, { method: "PUT", body: JSON.stringify(body) });

export default async function ({ page, stub, settle, shot, step, esc }) {
  const openSection = async () => {
    await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Backup & import", exact: true }).click();
    await settle(400);
  };
  await page.keyboard.press("Control+Comma");
  await settle(600);
  try {
    await step("settings backup & import", async () => {
      await openSection();
      await page.getByTestId("package-rules").getByLabel("Back up the Codex").waitFor({ timeout: 5000 });
      await shot("settings-packages");
      await page.locator("#pkg-backup").selectOption("admin");
      await settle(400);
      await shot("settings-packages-admin");
    });
    await step("settings backup & import as a viewer", async () => {
      await site(stub.url, { access: "users" });
      await settle(300);
      await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "General", exact: true }).click();
      await settle(200);
      await openSection();
      await page.getByTestId("package-rules-admin").waitFor({ timeout: 5000 });
      await shot("settings-packages-viewer");
      await page.locator(".oriel .logo").click();
      await settle(300);
      await page.locator('[data-cat="4"]').hover();
      await settle(300);
      await shot("menu-export-refused");
      await esc();
    });
  } finally {
    await site(stub.url, { reset: true });
    await rules(stub.url, { backup: "operator", import: "operator" });
    await settle(200);
    await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
    await settle(200);
  }
}
