// Shots of a delete's question (see scripts/shots.mjs for `ctx`): a playlist folder holding
// playlists (what happens to them, moved to another folder), a media bin folder, a bin with
// items on the Library page; a playlist folder deleted with its playlists moved up, then Undo
// putting 3 of 4 back (one "was moved since"); a song whose slide names a file not on this box
// (its tile says so). Every other delete is cancelled. The stub's routes:
// test/stub/routes/deletes.mjs and mediaAway.mjs (switched on here, off at the end).

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/deletes`, { method: "POST", body: JSON.stringify(body) });
const away = (url, on) => fetch(`${url}/api/v1/__stub/mediaAway`, { method: "POST", body: JSON.stringify({ on }) });

export default async function ({ page, stub, openPage, settle, shot, step, esc }) {
  await ctl(stub.url, { reset: true });
  await settle(400);
  const dialog = () => page.getByRole("dialog");
  const cancel = async () => {
    await dialog().getByRole("button", { name: "Cancel" }).click();
    await settle(300);
  };
  const toShow = async () => {
    await page.getByRole("radiogroup", { name: "Mode" }).getByRole("radio", { name: "Show" }).click();
    await settle(900);
    await page.mouse.move(5, 300);
  };
  const menu = async (target, item) => {
    await target.click({ button: "right" });
    await settle(250);
    await page.locator(`[data-menu-item="${item}"]`).click();
    await settle(400);
  };
  try {
    await step("delete: a playlist folder with playlists", async () => {
      await toShow();
      await menu(page.getByRole("button", { name: "Folder Sundays" }), "delete");
      await dialog().getByTestId("delete-dialog").waitFor({ timeout: 3000 });
      await shot("delete-folder-contents");
      await dialog().getByText("Move them to another folder…").click();
      await settle(300);
      await shot("delete-folder-move");
      await cancel();
    });

    await step("delete: a media bin folder", async () => {
      const bin = page.getByTestId("bottom-bin");
      await bin.getByRole("tab", { name: "Media", exact: true }).click();
      await settle(400);
      await menu(page.getByRole("list", { name: "Media bins" }).getByRole("button", { name: "Visuals" }), "delete-folder");
      await shot("delete-bin-folder");
      await cancel();
    });

    await step("delete: a bin with items", async () => {
      await openPage("Library");
      await page.getByRole("navigation", { name: "Library" }).locator(".node", { hasText: "Backgrounds" }).first().click();
      await settle(800);
      await page.getByRole("button", { name: "Delete bin" }).click();
      await settle(400);
      await shot("delete-bin-items");
      await cancel();
    });

    await step("undo: a playlist folder's playlists put back", async () => {
      await toShow();
      await menu(page.getByRole("button", { name: "Folder Seasonal" }), "delete");
      await dialog().getByText("Move them up one level").click();
      await dialog().getByRole("button", { name: "Delete", exact: true }).click();
      await settle(800);
      await page.getByRole("button", { name: "Folder Seasonal" }).waitFor({ state: "detached", timeout: 3000 });
      await page.mouse.move(5, 300);
      await shot("undo-folder-deleted");
      await page.keyboard.press("Control+z");
      await page.getByText("3 of 4 playlists went back; the others were moved since.").first().waitFor({ timeout: 3000 });
      await settle(500);
      await shot("undo-folder-put-back");
    });

    await step("media: a song's file not on this box", async () => {
      await away(stub.url, true);
      await toShow();
      await page.getByRole("list", { name: "Libraries" }).getByRole("button", { name: /^Songs/ }).click();
      await settle(500);
      await page.getByRole("list", { name: "Presentations" }).locator(".dname", { hasText: "Harbor Light" }).click();
      await settle(800);
      await page.getByTestId("slide-media-state").first().waitFor({ timeout: 5000 });
      await page.mouse.move(5, 300);
      await shot("media-not-here-slide");
    });
  } finally {
    await away(stub.url, false);
    await ctl(stub.url, { reset: true });
    await esc();
    await settle(300);
  }
  // Back to the playlist the next page's shots start from.
  await step("back to the playlist", async () => {
    await toShow();
    const playlists = page.getByRole("list", { name: "Playlists", exact: true });
    if (!(await playlists.getByText("Sunday Morning").isVisible().catch(() => false))) await playlists.getByText("Sundays").click();
    await playlists.getByText("Sunday Morning").click();
    await settle(600);
    await page.getByRole("list", { name: "Playlist items" }).getByText("Morning Lantern").click();
    await settle(400);
  });
}
