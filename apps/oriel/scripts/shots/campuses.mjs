// Shots of sharing between campuses (lane LIB-CAMPUSES; see scripts/shots.mjs for `ctx`):
// Settings ▸ Campuses (the shared folder, "Main Hall" published with a file on the way and one
// needing a choice, the on-demand choice, two collections offered by other campuses), one taken
// as a new collection, then the playlist's "media ready" mark on the Show page (3 of 40 not on
// the Lobby box), its boxes and Fetch now; a video over the campuses' size limit in the Library
// ("Fetch on request · 2.30 GB", Fetch now and Pin), pinned. The stub's routes:
// test/stub/routes/campuses.mjs and library.mjs.

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/campuses`, { method: "POST", body: JSON.stringify(body) });
const libCtl = (url, body) => fetch(`${url}/api/v1/__stub/library`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, stub, openPage, settle, shot, step }) {
  await ctl(stub.url, { reset: true });
  await page.keyboard.press("Control+Comma");
  await settle(600);
  try {
    const nav = page.getByRole("navigation", { name: "Settings sections" });
    await step("settings campuses", async () => {
      await nav.getByRole("button", { name: "Campuses", exact: true }).click();
      await settle(800);
      await shot("settings-campuses");
      const offered = page.getByTestId("campuses-available");
      await offered.scrollIntoViewIfNeeded();
      await settle(200);
      await shot("settings-campuses-available");
      await offered.getByRole("button", { name: "Take as a new collection" }).first().click();
      await settle(800);
      await shot("settings-campuses-taken");
      // Campus sync switched off (not saved): only what this box keeps is shown.
      const sync = page.getByTestId("campuses-sync");
      await sync.scrollIntoViewIfNeeded();
      await sync.getByRole("switch", { name: "Campus sync" }).click();
      await settle(300);
      await shot("settings-campuses-off");
    });
  } finally {
    await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
    await settle(300);
  }

  await step("playlist media ready", async () => {
    await ctl(stub.url, { ready: "behind" });
    await settle(1200);
    const mark = page.getByTestId("media-ready");
    await mark.waitFor({ timeout: 12000 });
    await shot("show-media-ready-mark");
    await mark.click();
    await settle(300);
    await shot("show-media-ready-boxes");
    await page.getByRole("dialog", { name: "Media ready" }).getByRole("button", { name: "Fetch now" }).click();
    await settle(800);
    await shot("show-media-ready-fetched");
    await page.getByRole("dialog", { name: "Media ready" }).getByRole("button", { name: "Close" }).click();
    await settle(200);
  });

  await step("fetch on request", async () => {
    await libCtl(stub.url, { reset: true, role: "normal" });
    stub.push({ type: "codexChanged", parts: ["status", "collections", "media"] });
    await openPage("Library");
    await settle(800);
    await page.getByRole("navigation", { name: "Library" }).locator(".node", { hasText: "Videos" }).first().click();
    await settle(800);
    await page.locator(".what .tile", { hasText: "Slow Clouds" }).first().click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-fetch-on-request");
    await page.getByTestId("item-fetch").getByRole("button", { name: "Pin" }).click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-pinned");
  });
  await libCtl(stub.url, { reset: true });
  await ctl(stub.url, { reset: true });
}
