// Shots of Vesper packages and the version history (see scripts/shots.mjs for `ctx`; the stub's
// routes/packages.mjs, made-up names only): Export ▸ Back Up Codex… before and after the file is
// made, File ▸ Package Playlist…, Import ▸ Codex Export File… (the choose step, the preview into
// a new collection, compared with an existing one with its conflicts asked, the result), and the editor's Version
// History…. Each dialog is closed with Esc; nothing changes in the stub's library.
import { editStub } from "../../test/stub/routes/edit.mjs";

export default async function ({ page, stub, settle, shot, step, esc }) {
  const menuItem = async (pane, name) => {
    await page.locator(".oriel .logo").click();
    await settle(150);
    await page.locator(`[data-cat="${pane}"]`).hover();
    await settle(150);
    await page.getByRole("menu").getByRole("menuitem", { name, exact: true }).click();
    await settle(500);
  };
  const dialog = () => page.locator(".ui-dialog");
  const pk = Buffer.concat([Buffer.from("PK\u0003\u0004"), Buffer.alloc(20_000, 3)]);

  await step("back up codex", async () => {
    await menuItem(4, "Back Up Codex…");
    await shot("package-collection");
    await dialog().getByRole("button", { name: "Make File" }).click();
    await page.getByTestId("package-download").waitFor({ timeout: 5000 });
    await settle(300);
    await shot("package-collection-made");
  });
  await esc();

  await step("package playlist", async () => {
    await menuItem(0, "Package Playlist…");
    await shot("package-playlist");
  });
  await esc();

  await step("import codex export file", async () => {
    await menuItem(3, "Codex Export File…");
    await shot("package-import");
    await dialog().locator('input[type="file"]').setInputFiles({ name: "Sunday Morning 2026-11-28.vesperplaylist", mimeType: "application/zip", buffer: pk });
    await page.getByTestId("package-preview").waitFor({ timeout: 5000 });
    await settle(300);
    await shot("package-import-preview");
    const target = dialog().locator("#pkg-target");
    const options = await target.locator("option").allTextContents();
    if (options.length > 1) {
      await target.selectOption({ index: 1 });
      await settle(500);
      await shot("package-import-existing");
      // Each conflict is asked: the first kept both, Skip all for the rest.
      if (await page.getByTestId("collision-ask").count()) {
        await dialog().getByRole("button", { name: "Keep both", exact: true }).click();
        await settle(200);
        await shot("package-import-conflict-2");
        await dialog().getByRole("button", { name: "Keep existing", exact: true }).click();
        await settle(300);
        await shot("package-import-answered");
      }
    }
    await dialog().getByRole("button", { name: "Import", exact: true }).click();
    await page.getByTestId("package-result").waitFor({ timeout: 5000 });
    await settle(200);
    await shot("package-import-done");
  });
  await esc();

  editStub.reset();
  editStub.on = true;
  try {
    stub.push({ type: "documentChanged", kind: "presentation", id: editStub.id, change: "changed" });
    await settle(600);
    await page.keyboard.press("Control+e");
    await settle(1500);
    await page.mouse.move(5, 300);
    await step("version history", async () => {
      await page.getByTestId("open-version-history").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("edit-version-history-button");
      await page.getByTestId("open-version-history").click();
      await page.getByRole("list", { name: "Earlier versions" }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("edit-version-history");
    });
    await esc();
  } finally {
    editStub.on = false;
    await page.keyboard.press("Control+s");
    await settle(800);
  }
}
