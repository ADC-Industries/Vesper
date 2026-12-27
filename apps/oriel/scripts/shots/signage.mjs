// Shots of the Signage page (docs/SIGNAGE-PLAN.md; see scripts/shots.mjs for `ctx`) on the stub's
// synthetic site (test/stub/routes/signage.mjs): the channels with their pictures, now/next and
// health, the Lobby's layout and week calendar (a slot past midnight, the now line), a slot
// picked, a slot made by dragging down a day, the playlist editor, the feeds with a preview and
// column mapping, the weather (its Temperature unit setting) and service times, the weather's place search and its status
// line (the last read failed, the forecast kept), a place picked (read again), the Override dialog (confirm) and the override
// showing, and Mosaic's source picker naming the signage channels.

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/signage`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, openPage, settle, shot, step, stub }) {
  const tab = async (name) => {
    await page.getByRole("radio", { name, exact: true }).click();
    await settle(200);
  };
  await ctl(stub.url, { reset: true });
  try {
    await openPage("Signage");
    await settle(300);
    await step("signage", async () => {
      await page.getByTestId("signage-channels").waitFor({ timeout: 5000 });
      await page.getByTestId("signage-calendar").waitFor({ timeout: 5000 });
      await settle(600);
      await shot("signage");
    });
    await step("signage: a slot", async () => {
      await page.getByTestId("signage-calendar").scrollIntoViewIfNeeded();
      await page.getByTestId("signage-block").first().click();
      await page.getByTestId("signage-slot").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("signage-calendar");
      // Drag down Tuesday from about 06:00 to 09:00: a new slot.
      const col = page.getByTestId("signage-day").nth(1);
      const box = await col.boundingBox();
      if (box) {
        await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.25);
        await page.mouse.down();
        await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.3, { steps: 4 });
        await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.375, { steps: 4 });
        await page.mouse.up();
      }
      await page.getByTestId("signage-block").nth(5).waitFor({ timeout: 5000 });
      await settle(400);
      await shot("signage-slot-made");
    });
    await step("signage: playlists", async () => {
      await tab("Playlists");
      const p = page.getByTestId("signage-playlists");
      await p.scrollIntoViewIfNeeded();
      await p.getByTestId("signage-item").first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("signage-playlists");
      // The Sunday playlist's video plays its sound: its switch is on.
      await p.getByRole("button", { name: /Sunday morning/ }).click();
      await settle(300);
      const sound = p.getByTestId("signage-item-sound");
      if ((await sound.count()) !== 1 || !(await sound.isChecked())) throw new Error("the video item's Play sound switch is not shown on");
      await shot("signage-playlist-sound");
    });
    await step("signage: feeds and settings", async () => {
      await tab("Feeds & weather");
      const f = page.getByTestId("signage-feeds");
      await f.scrollIntoViewIfNeeded();
      await f.getByRole("button", { name: "Add feed" }).click();
      const form = page.getByTestId("signage-feed-form");
      await form.getByPlaceholder("Events").fill("Calendar");
      await form.getByPlaceholder(/docs.google.com/).fill("https://calendar.example.org/events.csv");
      await form.getByRole("button", { name: "Preview" }).click();
      await page.getByTestId("signage-feed-preview").waitFor({ timeout: 5000 });
      await form.getByLabel("Title column").selectOption("Title");
      await form.getByLabel("When column").selectOption("Date");
      await page.getByTestId("signage-settings").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("signage-feeds");
      await form.getByRole("button", { name: "Cancel" }).click();
    });
    await step("signage: weather", async () => {
      const w = page.getByTestId("signage-settings");
      await w.scrollIntoViewIfNeeded();
      await page.getByTestId("signage-weather-now").waitFor({ timeout: 5000 });
      const status = await page.getByTestId("signage-weather").textContent();
      if (!/Kept the forecast read 40 min ago: timed out/.test(status ?? "")) throw new Error(`the weather's status line: ${status}`);
      await page.getByTestId("signage-place-q").fill("Riverton");
      await w.getByRole("button", { name: "Find" }).click();
      await page.getByTestId("signage-places").waitFor({ timeout: 5000 });
      await w.evaluate((el) => el.scrollIntoView({ block: "end" }));
      await settle(300);
      await shot("signage-weather-places");
      await page.getByRole("option", { name: /Riverton, Example State/ }).click();
      await page.getByTestId("signage-place").filter({ hasText: "Riverton" }).waitFor({ timeout: 5000 });
      await page.getByTestId("signage-weather").getByText(/Updated just now/).waitFor({ timeout: 5000 });
      await w.evaluate((el) => el.scrollIntoView({ block: "end" }));
      await settle(300);
      await shot("signage-weather");
      // The unit is only what its setting says: °F by default, °C when picked (and kept).
      const unit = page.getByTestId("signage-unit");
      if (!/Temperature unit/.test((await unit.textContent()) ?? "")) throw new Error("the Temperature unit setting isn't labelled");
      if ((await unit.getByRole("radio", { name: /°F/ }).getAttribute("aria-checked")) !== "true") throw new Error("the unit isn't °F after picking a place");
      await unit.getByRole("radio", { name: /°C/ }).click();
      await page.getByTestId("signage-weather-now").getByText(/°C/).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("signage-weather-celsius");
      await unit.getByRole("radio", { name: /°F/ }).click();
      await page.getByTestId("signage-weather-now").getByText(/°F/).waitFor({ timeout: 5000 });
    });
    await step("signage: override", async () => {
      await page.getByTestId("signage-override").click();
      const d = page.getByTestId("signage-override-dialog");
      await d.waitFor({ timeout: 5000 });
      await d.getByRole("textbox").fill("Severe weather: please move to the hallways away from windows");
      await page.getByRole("dialog").getByRole("button", { name: "Override…" }).click();
      await page.getByTestId("signage-override-go").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("signage-override-confirm");
      await page.getByTestId("signage-override-go").click();
      await page.getByTestId("signage-override-on").waitFor({ timeout: 5000 });
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.getByTestId("signage-override-on").scrollIntoViewIfNeeded();
      await settle(800);
      await shot("signage-override-on");
      await page.getByTestId("signage-override-clear").click();
      await page.getByTestId("signage-override-on").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("displays: signage sources", async () => {
      await openPage("Screens");
      await tab("Displays");
      await page.getByTestId("display-grid").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-tile").first().click();
      const feed = page.getByTestId("mosaic-feed");
      await feed.waitFor({ timeout: 5000 });
      await feed.locator("option", { hasText: "Signage: Lobby" }).waitFor({ state: "attached", timeout: 5000 });
      await settle(200);
      await shot("displays-signage-sources");
    });
    await tab("Screens");
  } finally {
    await ctl(stub.url, { reset: true });
  }
}
