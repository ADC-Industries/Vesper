// Shots of File ▸ Export's slides and order of service and File ▸ Print… (see scripts/shots.mjs
// for `ctx`; the stub's routes/exports.mjs answers): Presentation as PDF… and as Images… with
// the open presentation, the order of service with words and CCLI lines, and Print… for both.
// Nothing is saved or printed (the dialogs close with Esc).

export default async function ({ page, settle, shot, step, esc }) {
  const menu = async (pane, name) => {
    await page.locator(".oriel .logo").click();
    await settle(150);
    await page.locator(`[data-cat="${pane}"]`).hover();
    await settle(150);
    await page.getByRole("menu").getByRole("menuitem", { name, exact: true }).click();
    await settle(500);
  };
  await step("exports: the playlist and a song open", async () => {
    const playlists = page.getByRole("list", { name: "Playlists" });
    if (!(await playlists.getByText("Sunday Morning").isVisible().catch(() => false))) await playlists.getByText("Sundays").click();
    await playlists.getByText("Sunday Morning").click();
    await page.getByRole("list", { name: "Playlist items" }).getByText("Morning Lantern").click();
    await settle(600);
  });
  await step("export: presentation as PDF", async () => {
    await menu(4, "Presentation as PDF…");
    await shot("export-pdf");
  });
  await esc();
  await step("export: presentation as images", async () => {
    await menu(4, "Presentation as Images…");
    await page.getByRole("radio", { name: "JPEG" }).click();
    await settle(150);
    await shot("export-images");
  });
  await esc();
  await step("export: order of service", async () => {
    await menu(4, "Playlist as Order of Service…");
    await page.getByLabel("Words").check();
    await settle(600);
    await shot("export-order");
  });
  await esc();
  await step("print: the presentation", async () => {
    await menu(0, "Print…");
    await page.getByLabel("Per page").selectOption("4");
    await settle(150);
    await shot("print-slides");
  });
  await step("print: the order of service", async () => {
    await page.getByRole("radio", { name: "Order of Service" }).click();
    await settle(600);
    await shot("print-order");
  });
  await esc();
}
