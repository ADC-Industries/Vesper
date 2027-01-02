// Shots of Screens ▸ Displays and Channels (see scripts/shots.mjs for `ctx`) on the stub's
// synthetic site (test/stub/routes/mosaic.mjs) and its own displays (routes/screens.mjs): the one
// grid of every screen; one of this server's displays picked (its output, its test pattern, the
// way to its settings on Screens); a display box's screen picked (feed, box Identify and test
// pattern, settings that wait for Save, kept in step, a change waiting for a box that is away,
// display mode, sound, fallback slideshow and its offline mark); an Android display picked (only
// what it can do); test pattern on all; the video
// walls and their designer (two screens dragged in, Delete asking first, a wall whose box left
// the site); display power, the TV by HDMI-CEC and the power schedule; the site logo; a box never
// reached (one line); a change not applied on Screens, named on the other tabs. Channels: the
// list with a new one, and this server without an IDN Node.
import { screensStub } from "../../test/stub/routes/screens.mjs";

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/mosaic`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, openPage, settle, shot, step, stub }) {
  await ctl(stub.url, { reset: true });
  // This server's own displays (GET /displays, /outputs: the Screens stub).
  screensStub.start();
  const tab = async (name) => {
    await page.getByRole("radiogroup", { name: "Part of the Screens page" }).getByRole("radio", { name, exact: true }).click();
    await settle(200);
  };
  try {
    await openPage("Screens");
    await settle(300);
    await step("displays", async () => {
      await tab("Displays");
      await page.getByTestId("display-grid").waitFor({ timeout: 5000 });
      await page.getByTestId("own-tile").first().waitFor({ timeout: 5000 });
      await settle(900);
      await shot("displays");
    });
    await step("one of this server's displays", async () => {
      const own = page.getByTestId("own-tile").first();
      await own.click();
      const panel = page.getByTestId("display-panel");
      await panel.getByTestId("own-output").first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-own");
      // Its settings are on the Screens tab: the button goes there, with that screen open.
      await panel.getByTestId("own-set-up").first().click();
      await page.getByTestId("screen-name").waitFor({ state: "visible", timeout: 5000 });
      // A change there not applied: the other tabs say so, and Displays says nothing there waits.
      await page.getByTestId("screen-name").fill("Renamed");
      await tab("Displays");
      await page.getByTestId("unsaved-elsewhere").waitFor({ timeout: 3000 });
      await page.getByTestId("live-at-once").waitFor({ timeout: 3000 });
      if (await page.getByTestId("apply-btn").count()) throw new Error("Apply shows on Displays");
      await settle(300);
      await shot("displays-unsaved-elsewhere");
      await page.getByTestId("unsaved-elsewhere").click();
      await page.getByTestId("revert-btn").click();
      await tab("Displays");
      await page.getByTestId("mosaic-tile").first().waitFor({ timeout: 5000 });
    });
    await step("displays: screens kept in step", async () => {
      // Lobby HDMI-1 in "Front", in step; Lobby HDMI-2 in "Front" too.
      await page.getByTestId("mosaic-tile").nth(0).click();
      await page.getByTestId("mosaic-step").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-step").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-step");
    });
    await step("displays: a screen picked", async () => {
      await page.getByTestId("mosaic-tile").nth(2).click();
      await page.getByTestId("display-panel").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-screen");
      await page.getByTestId("mosaic-feed").selectOption({ label: "Channel: Main" });
      await page.getByTestId("mosaic-tile").nth(2).getByText("Channel Main").waitFor({ timeout: 5000 });
      await settle(500);
      await shot("displays-feed-changed");
    });
    await step("displays: a change waiting for a box that is away", async () => {
      // Side Screen Node is offline: its screen's feed change is kept, waiting for the box.
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Screen Node" }).first().click();
      await page.getByTestId("mosaic-screen-waiting").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-waiting");
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Screen Node" }).first().click();
      await settle(200);
    });
    await step("displays: an Android display", async () => {
      // Nursery TV, driven through the site: what it shows, Identify and Test pattern, and
      // nothing it doesn't have.
      const tile = page.getByTestId("mosaic-tile").filter({ hasText: "Nursery TV" });
      await tile.scrollIntoViewIfNeeded();
      await tile.click();
      const panel = page.getByTestId("display-panel");
      await panel.getByTestId("mosaic-feed").selectOption({ label: "Channel: Lobby" });
      await tile.getByText("Channel Lobby").waitFor({ timeout: 5000 });
      await panel.getByRole("button", { name: "Identify" }).click();
      for (const id of ["mosaic-settings", "mosaic-screen-mode", "mosaic-power", "mosaic-box-logo", "mosaic-update-needed"]) {
        if (await panel.getByTestId(id).count()) throw new Error(`an Android display shows ${id}`);
      }
      await settle(600);
      await shot("displays-android");
      await tile.click();
      await settle(200);
    });
    await step("displays: test pattern on all", async () => {
      await page.getByRole("button", { name: "Test pattern on all" }).click();
      await page.getByRole("button", { name: "Clear test patterns" }).waitFor({ timeout: 5000 });
      await settle(400);
      await shot("displays-test-pattern");
      await page.getByRole("button", { name: "Clear test patterns" }).click();
      await settle(300);
    });
    await step("displays: video walls", async () => {
      const wall = page.getByTestId("mosaic-wall").first();
      await wall.waitFor({ timeout: 5000 });
      await wall.scrollIntoViewIfNeeded();
      await settle(600);
      await shot("displays-walls");
      await wall.getByRole("button", { name: "Identify" }).click();
      await settle(300);
      await shot("displays-wall-identify");
    });
    await step("displays: the wall designer", async () => {
      await page.getByTestId("mosaic-new-wall").click();
      const d = page.getByTestId("mosaic-wall-designer");
      await d.waitFor({ timeout: 5000 });
      await d.getByLabel("Wall name").fill("Lobby wall");
      await d.getByLabel("Bezel between columns, mm").fill("12");
      await d.getByLabel("Screen's visible width, mm").fill("1210");
      await d.getByLabel("Screen's visible height, mm").fill("680");
      // Two screens dragged from the list into the cells.
      const chips = d.getByTestId("mosaic-wall-chip");
      const cells = d.getByTestId("mosaic-wall-cell");
      await page.getByTestId("mosaic-wall-cells").scrollIntoViewIfNeeded();
      await settle(300);
      for (const [n, cell] of [[1, 0], [2, 1]]) {
        await chips.filter({ hasText: `Lobby Display · ${n}` }).dragTo(cells.nth(cell));
        await chips.filter({ hasText: `Lobby Display · ${n}` }).getByText(`R1 C${cell + 1}`).waitFor({ timeout: 3000 });
      }
      await d.getByLabel("What the wall shows").selectOption({ label: "Channel: Lobby" });
      await d.scrollIntoViewIfNeeded();
      await settle(600);
      await shot("displays-wall-designer");
      await page.getByTestId("mosaic-wall-save").click();
      await page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" }).waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" }).scrollIntoViewIfNeeded();
      await settle(600);
      await shot("displays-wall-created");
      // Delete asks first (H08-6); Cancel keeps the wall.
      const made = page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" });
      await made.getByTestId("mosaic-wall-delete").click();
      await made.getByTestId("mosaic-wall-delete-ask").waitFor({ timeout: 3000 });
      await settle(200);
      await shot("displays-wall-delete-ask");
      await made.getByTestId("mosaic-wall-delete-ask").getByRole("button", { name: "Cancel" }).click();
      await page.getByTestId("display-grid").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-wall-tiles");
    });
    await step("displays: a wall whose box is gone (R1-5)", async () => {
      // The Stage wall's box left the site: its cells keep their screens, "(not listed now)",
      // and Save keeps them.
      await ctl(stub.url, { boxGone: "fp-stagewall" });
      const wall = page.getByTestId("mosaic-wall").filter({ hasText: "Stage wall" });
      await wall.getByTestId("mosaic-wall-status").getByText("Offline").waitFor({ timeout: 5000 });
      await wall.getByRole("button", { name: "Edit" }).click();
      const d = page.getByTestId("mosaic-wall-designer");
      await d.waitFor({ timeout: 5000 });
      const pick = d.getByLabel("Row 1, column 1: screen");
      if ((await pick.inputValue()) !== "fp-stagewall/1") throw new Error(`R1 C1 lost its screen: ${await pick.inputValue()}`);
      await pick.locator("option:checked", { hasText: "Screen 1 (not listed now)" }).waitFor({ state: "attached", timeout: 3000 });
      await page.getByTestId("mosaic-wall-cells").scrollIntoViewIfNeeded();
      await settle(400);
      await shot("displays-wall-box-gone");
      await d.getByLabel("Bezel between rows, mm").fill("4");
      await page.getByTestId("mosaic-wall-save").click();
      await d.waitFor({ state: "detached", timeout: 5000 });
      await wall.getByText("2 × 2 · 4 screens · bezels 3.5 / 4 mm").waitFor({ timeout: 5000 });
      await ctl(stub.url, { reset: true });
    });
    await step("a display mode per screen (D3)", async () => {
      const foyer = page.getByTestId("mosaic-tile").filter({ hasText: "Example Monitor" });
      await foyer.scrollIntoViewIfNeeded();
      await foyer.click();
      const mode = page.getByTestId("mosaic-screen-mode");
      await mode.waitFor({ timeout: 5000 });
      await mode.getByRole("combobox").selectOption({ label: "1280×720 · 60 Hz" });
      await mode.getByText("Shows 1280×720 now").waitFor({ timeout: 5000 });
      await page.getByTestId("display-panel").scrollIntoViewIfNeeded();
      await settle(400);
      await shot("displays-vesper-box");
    });
    await step("displays: a screen's sound on a Vesper box (S1)", async () => {
      const row = page.getByTestId("mosaic-screen-sound");
      await row.getByText("Off: the feed plays without sound here.").waitFor({ timeout: 5000 });
      await row.getByRole("switch").first().click();
      const dev = page.getByTestId("mosaic-sound-device");
      await dev.locator("option", { hasText: "Example HDMI (device 7)" }).waitFor({ state: "attached", timeout: 5000 });
      const labels = await dev.locator("option").allTextContents();
      if (labels[0] !== "The box's default (Example HDMI (device 3))") throw new Error(`the default first: ${labels}`);
      await dev.selectOption({ label: "Example HDMI (device 7) · 8 ch" });
      await row.locator('input[type="range"]').fill("-6");
      await page.getByTestId("mosaic-sound-volume").getByText("−6 dB").waitFor({ timeout: 3000 });
      await page.getByTestId("display-panel").getByRole("button", { name: "Save settings" }).click();
      await settle(400);
      const st = await (await fetch(`${stub.url}/api/v1/mosaic`)).json();
      const saved = st.boxes.find((b) => b.machine === "fp-foyer").screens[0].settings.sound;
      if (saved?.device !== "hw:CARD=HDMI,DEV=7" || saved.volumeDb !== -6 || saved.mute) throw new Error(`saved: ${JSON.stringify(saved)}`);
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-screen-sound");
    });
    await step("displays: a screen's fallback slideshow (D9)", async () => {
      const row = page.getByTestId("mosaic-screen-slideshow");
      await row.getByText("Lobby: 4 stills, 3.4 MB on the box").waitFor({ timeout: 5000 });
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-slideshow");
      await row.getByRole("switch").click();
      await row.getByText("Off").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-slideshow-off");
      await row.getByRole("switch").click();
      await row.getByText("Lobby: 4 stills").waitFor({ timeout: 5000 });
    });
    await step("displays: the offline mark over the slideshow's stills (O1)", async () => {
      const row = page.getByTestId("mosaic-screen-offline-mark");
      await row.getByText("in the corner while the stills play").waitFor({ timeout: 5000 });
      await row.getByRole("switch").click();
      await row.getByText("The stills play without a mark").waitFor({ timeout: 5000 });
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-offline-mark-off");
      await row.getByRole("switch").click();
      await row.getByText("in the corner while the stills play").waitFor({ timeout: 5000 });
    });
    await step("displays: a box's test pattern and a screen on its fallback (D6)", async () => {
      // The Foyer box's second screen lost its source: the logo after the hold ("Fallback").
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Monitor" }).getByText("Fallback").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-box-test-pattern").click();
      await page.getByTestId("mosaic-box-test-pattern").getByText("Box test patterns off").waitFor({ timeout: 5000 });
      await page.getByTestId("display-panel").scrollIntoViewIfNeeded();
      await settle(400);
      await shot("displays-box-test-pattern");
      await page.getByTestId("mosaic-box-test-pattern").click();
      await page.getByTestId("mosaic-box-test-pattern").getByText("Test pattern on box").waitFor({ timeout: 5000 });
    });
    await step("displays: display power (D10)", async () => {
      // The Foyer screen's power: off by hand (standby), HDMI-CEC present; the box's schedule.
      const pw = page.getByTestId("mosaic-power");
      await pw.waitFor({ timeout: 5000 });
      await pw.getByRole("button", { name: "Screen off" }).click();
      await pw.getByText("Standby").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-tile").filter({ hasText: "Foyer Display" }).getByTestId("mosaic-tile-power").waitFor({ timeout: 5000 });
      await pw.scrollIntoViewIfNeeded();
      await settle(400);
      await shot("displays-power");
      // HDMI-CEC (lane screens): Foyer's TV on /dev/cec0; switched to this input, then standby.
      const tv = page.getByTestId("mosaic-tv");
      await tv.waitFor({ timeout: 5000 });
      await tv.getByTestId("mosaic-tv-input").click();
      await page.getByTestId("mosaic-tv-note").getByText("Asked to switch to this input").waitFor({ timeout: 5000 });
      // Its volume (IDN Beta69): the TV says 35; Vol + once, then Mute.
      const vol = page.getByTestId("mosaic-tv-volume");
      await vol.getByTestId("mosaic-tv-sound").getByText("Volume 35").waitFor({ timeout: 5000 });
      await vol.getByTestId("mosaic-tv-volume-up").click();
      await vol.getByTestId("mosaic-tv-sound").getByText("Volume 36").waitFor({ timeout: 5000 });
      await tv.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-tv");
      await vol.getByTestId("mosaic-tv-mute").click();
      await vol.getByTestId("mosaic-tv-sound").getByText("Muted").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-tv-muted");
      const boxes = page.getByTestId("mosaic-power-boxes");
      await boxes.getByText("Mon–Sat 07:30 on").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-power-edit").click();
      const ed = page.getByTestId("mosaic-power-editor");
      await ed.waitFor({ timeout: 5000 });
      await ed.getByRole("button", { name: "Add a change" }).click();
      await ed.getByLabel("Change 5's time").fill("25:00");
      await ed.getByText("Row 5: a time as HH:MM").waitFor({ timeout: 3000 });
      await boxes.scrollIntoViewIfNeeded();
      await settle(400);
      await shot("displays-power-schedule");
      await ed.getByLabel("Change 5's time").fill("18:00");
      await ed.getByTestId("mosaic-power-apply").click();
      await boxes.getByText("every day 18:00 on").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("displays-power-applied");
    });
    await step("the site logo (M3)", async () => {
      const logo = page.getByTestId("mosaic-logo");
      await logo.scrollIntoViewIfNeeded();
      await logo.getByText("on 2 of 4 display boxes (1 can't keep one yet)").waitFor({ timeout: 5000 });
      await settle(400);
      await shot("displays-logo");
    });
    await step("a display box never reached", async () => {
      await ctl(stub.url, { neverReached: true });
      const line = page.getByTestId("mosaic-not-reached");
      await line.getByText("Set its address in Vesper Site Manager.").waitFor({ timeout: 5000 });
      await line.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("displays-not-reached");
      await ctl(stub.url, { reset: true });
    });
    await step("channels", async () => {
      await tab("Channels");
      await page.getByLabel("New channel name").fill("Overflow");
      await page.getByRole("button", { name: "Create channel" }).click();
      await page.getByTestId("mosaic-channels").getByText("Overflow", { exact: true }).waitFor({ timeout: 5000 });
      if (await page.getByTestId("mosaic-idn-node").count()) throw new Error("a line about an IDN Node that is fine");
      await settle(400);
      await shot("displays-channels");
    });
    await step("channels: this server without an IDN Node (client only)", async () => {
      await fetch(`${stub.url}/api/v1/__stub/site`, {
        method: "POST",
        body: JSON.stringify({ idnNode: { mode: "unavailable", clientOnly: true, reason: "hosting the IDN Node is off on this machine (client only) and no IDN Node runs here" } }),
      });
      await openPage("Library");
      stub.push({ type: "siteChanged", parts: ["status"] });
      await openPage("Screens");
      await tab("Channels");
      await page.getByTestId("mosaic-idn-node").waitFor({ timeout: 5000 });
      await settle(400);
      await shot("displays-idn-node-none");
    });
    await tab("Screens");
    await step("a server without display boxes (no `mosaic`)", async () => {
      // Only its own displays: no Channels, walls or power, and the boxes aren't asked for.
      const asked = [];
      page.on("request", (r) => /\/api\/v1\/mosaic/.test(r.url()) && asked.push(r.url()));
      await page.route("**/api/v1/server", async (route) => {
        const r = await route.fetch();
        const j = await r.json();
        await route.fulfill({ response: r, json: { ...j, capabilities: j.capabilities.filter((c) => c !== "mosaic") } });
      });
      await page.reload();
      await settle(1200);
      await tab("Displays");
      await page.getByTestId("own-tile").first().waitFor({ timeout: 5000 });
      await settle(600);
      if (await page.getByRole("radio", { name: "Channels", exact: true }).count()) throw new Error("Channels shows without display boxes");
      if (await page.getByTestId("mosaic-tile").count()) throw new Error("a display box's screen shows");
      if (asked.length) throw new Error(`asked for the display boxes: ${asked[0]}`);
      await shot("displays-no-boxes");
    });
  } finally {
    await fetch(`${stub.url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify({ reset: true }) });
    screensStub.stop();
    await ctl(stub.url, { reset: true });
  }
}
