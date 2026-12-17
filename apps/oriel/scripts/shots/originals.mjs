// Shots of an imported presentation's original file in the Library (see scripts/shots.mjs for
// `ctx`), with the stub's originals routes (test/stub/routes/originals.mjs; made-up names): the
// song's "Original file" row with Download and Remove…, the same file not on this box (a show
// box) and gone from the media library, then Remove… with its confirmation and the song after.
// The stub's original is switched on for these shots only.
import { originalsStub } from "../../test/stub/routes/originals.mjs";

export default async function ({ page, openPage, shot, settle, step }) {
  Object.assign(originalsStub, { on: true, state: "local", removed: false });
  const where = page.getByRole("navigation", { name: "Library" });
  const row = (name) => page.locator(".what .row", { hasText: name }).first();
  const pick = async (state) => {
    originalsStub.state = state;
    // (Another song, then back: the panel asks again.)
    await row("Harbor Light").click();
    await settle(400);
    await row("Welcome").click();
    await page.getByTestId("song-original").waitFor({ timeout: 5000 });
    await settle(600);
    await page.mouse.move(5, 300);
  };
  try {
    await openPage("Library");
    await settle(600);
    await where.locator(".node", { hasText: "All songs" }).first().click();
    await settle(400);

    await step("an imported song's original file", async () => {
      await pick("local");
      await shot("page-library-song-original");
    });

    await step("the original elsewhere", async () => {
      await pick("notLocal");
      await shot("page-library-song-original-not-here");
      await pick("missing");
      await shot("page-library-song-original-missing");
    });

    await step("remove the original", async () => {
      await pick("local");
      await page.getByTestId("song-original").getByRole("button", { name: "Remove…" }).click();
      await settle(300);
      await shot("page-library-song-original-remove");
      await page.getByRole("dialog").getByRole("button", { name: "Remove", exact: true }).click();
      await settle(900);
      await page.mouse.move(5, 300);
      await shot("page-library-song-original-removed");
    });
  } finally {
    Object.assign(originalsStub, { on: false, state: "local", removed: false });
  }
}
