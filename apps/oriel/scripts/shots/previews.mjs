// Shots of preview copies (crates/protocol/README.md, "Preview copies"; see scripts/shots.mjs for
// `ctx`): the Library's video playing its preview copy (marked), one without a copy (the original),
// and Settings ▸ Media's "Preview copies" card, working and then waiting for FFmpeg's ffmpeg.
// The stub's routes: test/stub/routes/codex-previews.mjs.
import { previewStub } from "../../test/stub/routes/codex-previews.mjs";

export default async function ({ page, openPage, shot, settle, step, esc }) {
  await openPage("Library");
  await settle(800);
  const where = page.getByRole("navigation", { name: "Library" });
  const node = (name) => where.locator(".node", { hasText: name }).first();
  const tile = (name) => page.locator(".what .tile", { hasText: name }).first();

  await step("a video with a preview copy", async () => {
    await node("Videos").click();
    await settle(800);
    await tile("Light Leaks").click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-preview-copy");
  });

  await step("a video without one (the original)", async () => {
    await tile("Ocean Shimmer").click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-video-original");
  });

  await step("back to All songs", async () => {
    await node("All songs").click();
    await settle(300);
  });
  await esc();

  await page.keyboard.press("Control+Comma");
  await settle(600);
  try {
    const nav = page.getByRole("navigation", { name: "Settings sections" });
    await step("settings media: preview copies", async () => {
      await nav.getByRole("button", { name: "Media", exact: true }).click();
      await settle(1200);
      await page.getByTestId("preview-copies").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("settings-media-previews");
    });
    await step("settings media: ffmpeg missing", async () => {
      previewStub.missing = true;
      // The card asks again every 5 s.
      await settle(5600);
      await page.getByTestId("preview-copies").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("settings-media-previews-missing");
    });
  } finally {
    previewStub.missing = false;
    await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
    await settle(200);
  }
}
