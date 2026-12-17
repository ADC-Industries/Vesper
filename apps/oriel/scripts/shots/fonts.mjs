// Shots of the media library's fonts (see scripts/shots.mjs for `ctx`), with the stub's fonts
// routes (test/stub/routes/fonts.mjs; made-up names): the Show page's warning mark that a box
// lacks a font the open playlist uses, with its list open. The stub's report is switched on
// for these shots only (every other shot shows no mark).
import { fontsStub } from "../../test/stub/routes/fonts.mjs";

export default async function ({ page, settle, shot, step, stub, esc }) {
  // The mark asks again when a document changes.
  const nudge = () => stub.push({ type: "documentChanged", kind: "presentation", id: "5eed0000-0000-4000-8000-00000000f0f0", change: "changed" });
  fontsStub.missing = true;
  try {
    await step("fonts missing mark", async () => {
      await page.keyboard.press("Control+s");
      await settle(600);
      nudge();
      const mark = page.locator("[data-font-warning]").first();
      await mark.waitFor({ timeout: 5000 });
      await settle(300);
      await shot("fonts-missing-mark");
      await mark.click();
      await settle(300);
      await shot("fonts-missing-list");
      await esc();
      await settle(200);
    });
  } finally {
    fontsStub.missing = false;
    nudge();
    await settle(1300);
  }
}
