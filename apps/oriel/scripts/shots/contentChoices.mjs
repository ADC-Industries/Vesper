// Shots of content choices between campuses and a delete's scope (see scripts/shots.mjs for
// `ctx`): the "2 versions" and "Held" badges on the Show page's songs and playlists, the choice
// dialog (what happened, both sides, Load their copy / Keep mine), after loading theirs (Undo),
// a held song; the delete questions in a collection synced with "South Campus": a song (only
// here or everywhere), a playlist folder holding playlists (their own sync, with "East
// Campus": what happens to them, moved to another folder), a media bin folder, a bin with items
// on the Library page; Settings ▸ Campuses' "Accept deletes made everywhere" and each
// collection's playlists' own sharing; a song whose slide names a file not on this box yet (its
// tile says so); "Load their copy" undone (the exact version), and a playlist folder deleted
// with its playlists moved up, then Undo putting 3 of 4 back (one "was moved since"). Every other
// delete is cancelled. The stub's routes:
// test/stub/routes/contentChoices.mjs and mediaAway.mjs (switched on here, off at the end).

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/choices`, { method: "POST", body: JSON.stringify(body) });
const away = (url, on) => fetch(`${url}/api/v1/__stub/mediaAway`, { method: "POST", body: JSON.stringify({ on }) });

export default async function ({ page, stub, openPage, settle, shot, step, esc }) {
  await ctl(stub.url, { reset: true, on: true, synced: true });
  await settle(800);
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
    await step("choices: badges", async () => {
      await toShow();
      await page.getByRole("list", { name: "Libraries" }).getByRole("button", { name: /^Songs/ }).click();
      await settle(700);
      await page.getByRole("list", { name: "Presentations" }).getByTestId("choice-badge").first().waitFor({ timeout: 5000 });
      await shot("choices-badges");
    });

    await step("choices: the dialog", async () => {
      await page.getByRole("list", { name: "Presentations" }).getByTestId("choice-badge").filter({ hasText: "2 versions" }).first().click();
      await settle(400);
      await shot("choices-dialog");
      await dialog().getByRole("button", { name: "Load their copy" }).click();
      await settle(600);
      await shot("choices-dialog-loaded");
      // Undo restores the exact version the server kept (`replaced`).
      await dialog().getByRole("button", { name: "Undo" }).click();
      await page.getByText(/Put your version of “Evening Ember” back/).first().waitFor({ timeout: 3000 });
      await settle(300);
      await shot("choices-undone");
    });

    await step("choices: a held song", async () => {
      await page.getByRole("list", { name: "Presentations" }).getByTestId("choice-badge").filter({ hasText: "Held" }).click();
      await settle(400);
      await shot("choices-held");
      // (The footer's Close; the title bar has one too.)
      await dialog().getByRole("button", { name: "Close" }).last().click();
      await settle(300);
    });

    await step("delete: a song in a synced collection", async () => {
      await menu(page.getByRole("list", { name: "Presentations" }).locator(".dname", { hasText: "Harbor Light" }), "delete");
      await dialog().getByTestId("delete-scope").waitFor({ timeout: 3000 });
      await shot("delete-scope");
      await cancel();
    });

    await step("delete: a playlist folder with playlists", async () => {
      // Playlists have their own sync: the question names their campuses.
      await ctl(stub.url, { playlists: true });
      await settle(600);
      await menu(page.getByRole("button", { name: "Folder Sundays" }), "delete");
      await dialog().getByTestId("delete-scope").getByText(/East Campus/).waitFor({ timeout: 3000 });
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

    await step("settings: accept deletes made everywhere", async () => {
      await page.keyboard.press("Control+Comma");
      await settle(600);
      await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Campuses", exact: true }).click();
      await settle(800);
      await page.getByTestId("campuses-accept-deletes").scrollIntoViewIfNeeded();
      await shot("settings-campuses-accept-deletes");
      await page.getByTestId("campuses-collections").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("settings-campuses-playlists");
      await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
      await settle(300);
    });
    await step("undo: a playlist folder's playlists put back", async () => {
      await toShow();
      await menu(page.getByRole("button", { name: "Folder Seasonal" }), "delete");
      await dialog().getByText("Move them up one level").click();
      await dialog().getByRole("button", { name: "Only here" }).click();
      await settle(800);
      await page.getByRole("button", { name: "Folder Seasonal" }).waitFor({ state: "detached", timeout: 3000 });
      await page.mouse.move(5, 300);
      await shot("undo-folder-deleted");
      await page.keyboard.press("Control+z");
      await page.getByText("3 of 4 playlists went back; the others were moved since.").first().waitFor({ timeout: 3000 });
      await settle(500);
      await shot("undo-folder-put-back");
    });

    await step("media: a song's file not on this box yet", async () => {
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
    await ctl(stub.url, { reset: true, on: false, synced: false });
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
