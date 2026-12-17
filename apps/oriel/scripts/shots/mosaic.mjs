// Shots of Site ▸ Displays (Vesper Mosaic; see scripts/shots.mjs for `ctx`) on the stub's
// synthetic site (test/stub/routes/mosaic.mjs): the grid of display screens, a screen picked
// (its feed, Identify, Test pattern, settings), a feed changed to a channel, the channels with a new one, this server's own
// displays (read-only, Configure Screens), and Site ▸ Devices with the boxes' Mosaic status.
// Video walls (round M2): the "Stage wall" card (its picture cut by the tiles, in step), the wall
// designer with two screens dragged into a new wall's cells, the new wall made, and a wall being
// identified (each tile's row and column), a wall's Delete asking first, and a wall whose
// display box left the site, its cells kept "(not listed now)". Batch 15 (M3): a box's address
// (from the site), "Other machines of the site" (made display boxes by their Launcher's role),
// the channels' routers, and the site logo card. This server's IDN Node above the channels
// (hosted in Vesper; none, with hosting off). D3: a box's panel (its program and version, a
// display mode per screen; R10: a note, the box says it is another machine).
// D8: that box's diagnostics in its panel (the box's section, problems first with their fixes,
// then IDN's network checks on the box once they are done).
// D6: a box's own Identify / Test pattern buttons, and a screen on its fallback (the logo).
// D9: the screen's fallback slideshow (the signage its feed shows, as stills on the box),
// switched off and on again.
// A screen of a box that is away with a change waiting for it.
// O1: the "offline" mark over the slideshow's stills, switched off and on again.
// D10: display power (a screen off by hand, HDMI-CEC present, the boxes' schedules and the
// schedule editor).
// S1: a Vesper box's screen's Sound row: off, then on with a card of the box's (HDMI 7 of two
// HDMI outputs of one name), a volume under 0 dB and saved.
import { screensStub } from "../../test/stub/routes/screens.mjs";

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/mosaic`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, openPage, settle, shot, step, stub }) {
  await ctl(stub.url, { reset: true });
  // This server's own displays (GET /displays, /outputs: the Screens stub).
  screensStub.start();
  try {
    await openPage("Site");
    await settle(300);
    await step("site devices: mosaic status", async () => {
      await page.getByTestId("device-mosaic").first().waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-devices-mosaic");
    });
    await step("site displays", async () => {
      await page.getByTestId("site-tab-displays").click();
      await page.getByTestId("mosaic-grid").waitFor({ timeout: 5000 });
      await settle(600);
      await shot("site-displays");
    });
    await step("site displays: screens kept in step", async () => {
      // Lobby HDMI-1 in "Front", in step; Lobby HDMI-2 in "Front" too.
      await page.getByTestId("mosaic-tile").nth(0).click();
      await page.getByTestId("mosaic-step").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-step").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-step");
    });
    await step("site displays: a screen picked", async () => {
      await page.getByTestId("mosaic-tile").nth(2).click();
      await page.getByTestId("mosaic-detail").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-displays-screen");
      await page.getByTestId("mosaic-feed").selectOption({ label: "Channel: Main" });
      await page.getByTestId("mosaic-tile").nth(2).getByText("Channel Main").waitFor({ timeout: 5000 });
      await settle(500);
      await shot("site-displays-feed-changed");
    });
    await step("site displays: a change waiting for a box that is away", async () => {
      // Side Screen Node is offline: its screen's feed change is kept, waiting for the box.
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Screen Node" }).first().click();
      await page.getByTestId("mosaic-screen-waiting").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-displays-waiting");
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Screen Node" }).first().click();
      await settle(200);
    });
    await step("site displays: test pattern on all", async () => {
      await page.getByRole("button", { name: "Test pattern on all" }).click();
      await page.getByRole("button", { name: "Clear test patterns" }).waitFor({ timeout: 5000 });
      await settle(400);
      await shot("site-displays-test-pattern");
      await page.getByRole("button", { name: "Clear test patterns" }).click();
      await settle(300);
    });
    await step("site displays: video walls", async () => {
      const wall = page.getByTestId("mosaic-wall").first();
      await wall.waitFor({ timeout: 5000 });
      await wall.scrollIntoViewIfNeeded();
      await settle(600);
      await shot("site-displays-walls");
      await wall.getByRole("button", { name: "Identify" }).click();
      await settle(300);
      await shot("site-displays-wall-identify");
    });
    await step("site displays: the wall designer", async () => {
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
      await shot("site-displays-wall-designer");
      await page.getByTestId("mosaic-wall-save").click();
      await page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" }).waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" }).scrollIntoViewIfNeeded();
      await settle(600);
      await shot("site-displays-wall-created");
      // Delete asks first (H08-6); Cancel keeps the wall.
      const made = page.getByTestId("mosaic-wall").filter({ hasText: "Lobby wall" });
      await made.getByTestId("mosaic-wall-delete").click();
      await made.getByTestId("mosaic-wall-delete-ask").waitFor({ timeout: 3000 });
      await settle(200);
      await shot("site-displays-wall-delete-ask");
      await made.getByTestId("mosaic-wall-delete-ask").getByRole("button", { name: "Cancel" }).click();
      await page.getByTestId("mosaic-grid").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-wall-tiles");
    });
    await step("site displays: a wall whose box is gone (R1-5)", async () => {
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
      await shot("site-displays-wall-box-gone");
      await d.getByLabel("Bezel between rows, mm").fill("4");
      await page.getByTestId("mosaic-wall-save").click();
      await d.waitFor({ state: "detached", timeout: 5000 });
      await wall.getByText("2 × 2 · 4 screens · bezels 3.5 / 4 mm").waitFor({ timeout: 5000 });
      await ctl(stub.url, { reset: true });
    });
    await step("site displays: channels and this server's displays", async () => {
      await page.getByLabel("New channel name").fill("Overflow");
      await page.getByRole("button", { name: "Create channel" }).click();
      await page.getByTestId("mosaic-channels").getByText("Overflow", { exact: true }).waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-channels").scrollIntoViewIfNeeded();
      await page.getByTestId("mosaic-idn-node").getByText("runs inside Vesper").waitFor({ timeout: 5000 });
      await settle(400);
      await shot("site-displays-channels");
      const own = page.getByTestId("mosaic-own");
      if (await own.count()) {
        await own.scrollIntoViewIfNeeded();
        await settle(200);
        await shot("site-displays-own");
      }
    });
    await step("site displays: this server without an IDN Node (client only)", async () => {
      await fetch(`${stub.url}/api/v1/__stub/site`, {
        method: "POST",
        body: JSON.stringify({ idnNode: { mode: "unavailable", clientOnly: true, reason: "hosting the IDN Node is off on this machine (client only) and no IDN Node runs here" } }),
      });
      await openPage("Library");
      await openPage("Site");
      await page.getByTestId("site-tab-displays").click();
      const note = page.getByTestId("mosaic-idn-node");
      await note.getByText("has no IDN Node").waitFor({ timeout: 5000 });
      await note.scrollIntoViewIfNeeded();
      await settle(400);
      await shot("site-displays-idn-node-none");
      await fetch(`${stub.url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify({ reset: true }) });
      await openPage("Library");
      await openPage("Site");
      await page.getByTestId("site-tab-displays").click();
      await page.getByTestId("mosaic-grid").waitFor({ timeout: 5000 });
    });
    await step("site displays: a box's address (M3)", async () => {
      await page.getByTestId("mosaic-grid").scrollIntoViewIfNeeded();
      // The screen picked earlier may still be selected: a click would close it.
      const addr = page.getByTestId("mosaic-box-address");
      if (!(await addr.isVisible())) await page.getByTestId("mosaic-tile").nth(2).click();
      await addr.waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-address-from").getByText("where the site sees its IDN Node").waitFor({ timeout: 3000 });
      await addr.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-box-address");
    });
    await step("site displays: an older box with a note (D3)", async () => {
      // Its program and version, a display mode picked from its display's modes.
      const foyer = page.getByTestId("mosaic-tile").filter({ hasText: "Example Monitor" });
      await foyer.scrollIntoViewIfNeeded();
      await foyer.click();
      const mode = page.getByTestId("mosaic-screen-mode");
      await mode.waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-box-product").getByText("Vesper Mosaic Display 0.1.0").waitFor({ timeout: 3000 });
      await page.getByTestId("mosaic-box-note").getByText("the box says it is machine").waitFor({ timeout: 3000 });
      // B27: the box's IDN Node came back to this site by itself; the other site it remembers.
      await page.getByTestId("mosaic-box-site").getByText("Switched to Example Church (auto)").waitFor({ timeout: 3000 });
      await mode.getByRole("combobox").selectOption({ label: "1280×720 · 60 Hz" });
      await mode.getByText("Shows 1280×720 now").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-detail").scrollIntoViewIfNeeded();
      await settle(400);
      await shot("site-displays-vesper-box");
    });
    await step("site displays: a screen's sound on a Vesper box (S1)", async () => {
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
      await page.getByTestId("mosaic-detail").getByRole("button", { name: "Save settings" }).click();
      await settle(400);
      const st = await (await fetch(`${stub.url}/api/v1/mosaic`)).json();
      const saved = st.boxes.find((b) => b.machine === "fp-foyer").screens[0].settings.sound;
      if (saved?.device !== "hw:CARD=HDMI,DEV=7" || saved.volumeDb !== -6 || saved.mute) throw new Error(`saved: ${JSON.stringify(saved)}`);
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-screen-sound");
    });
    await step("site displays: a screen's fallback slideshow (D9)", async () => {
      const row = page.getByTestId("mosaic-screen-slideshow");
      await row.getByText("Lobby: 4 stills, 3.4 MB on the box").waitFor({ timeout: 5000 });
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-slideshow");
      await row.getByRole("switch").click();
      await row.getByText("Off").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-displays-slideshow-off");
      await row.getByRole("switch").click();
      await row.getByText("Lobby: 4 stills").waitFor({ timeout: 5000 });
    });
    await step("site displays: the offline mark over the slideshow's stills (O1)", async () => {
      const row = page.getByTestId("mosaic-screen-offline-mark");
      await row.getByText("in the corner while the stills play").waitFor({ timeout: 5000 });
      await row.getByRole("switch").click();
      await row.getByText("The stills play without a mark").waitFor({ timeout: 5000 });
      await row.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-offline-mark-off");
      await row.getByRole("switch").click();
      await row.getByText("in the corner while the stills play").waitFor({ timeout: 5000 });
    });
    await step("site displays: a box's test pattern and a screen on its fallback (D6)", async () => {
      // The Foyer box's second screen lost its source: the logo after the hold ("Fallback").
      await page.getByTestId("mosaic-tile").filter({ hasText: "Side Monitor" }).getByText("Fallback").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-box-test-pattern").click();
      await page.getByTestId("mosaic-box-test-pattern").getByText("Box test patterns off").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-detail").scrollIntoViewIfNeeded();
      await settle(400);
      await shot("site-displays-box-test-pattern");
      await page.getByTestId("mosaic-box-test-pattern").click();
      await page.getByTestId("mosaic-box-test-pattern").getByText("Test pattern on box").waitFor({ timeout: 5000 });
    });
    await step("site displays: a Vesper box's diagnostics (D8)", async () => {
      const d = page.getByTestId("mosaic-box-diagnostics");
      await d.waitFor({ timeout: 5000 });
      await d.getByText("2 things are worth checking.").first().waitFor({ timeout: 5000 });
      await d.getByText("14 other devices announce themselves").waitFor({ timeout: 10000 });
      const first = await d.locator("[data-check]").first().getAttribute("data-check");
      if (first !== "box.contact") throw new Error(`problems first: ${first}`);
      await d.scrollIntoViewIfNeeded();
      await settle(400);
      await shot("site-displays-box-diagnostics");
      await d.locator("section").first().scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-displays-box-diagnostics-top");
    });
    await step("site displays: display power (D10)", async () => {
      // The Foyer screen's power: off by hand (standby), HDMI-CEC present; the box's schedule.
      const pw = page.getByTestId("mosaic-power");
      await pw.waitFor({ timeout: 5000 });
      await pw.getByRole("button", { name: "Screen off" }).click();
      await pw.getByText("Standby").waitFor({ timeout: 5000 });
      await page.getByTestId("mosaic-tile").filter({ hasText: "Foyer Display" }).getByTestId("mosaic-tile-power").waitFor({ timeout: 5000 });
      await pw.scrollIntoViewIfNeeded();
      await settle(400);
      await shot("site-displays-power");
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
      await shot("site-displays-tv");
      await vol.getByTestId("mosaic-tv-mute").click();
      await vol.getByTestId("mosaic-tv-sound").getByText("Muted").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-displays-tv-muted");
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
      await shot("site-displays-power-schedule");
      await ed.getByLabel("Change 5's time").fill("18:00");
      await ed.getByTestId("mosaic-power-apply").click();
      await boxes.getByText("every day 18:00 on").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-displays-power-applied");
    });
    await step("site displays: other machines and the site logo (M3)", async () => {
      const machines = page.getByTestId("mosaic-machines");
      await machines.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-displays-machines");
      if (await machines.getByRole("button").count()) throw new Error("other machines become display boxes through their Launcher");
      const logo = page.getByTestId("mosaic-logo");
      await logo.scrollIntoViewIfNeeded();
      await logo.getByText("on 2 of 4 display boxes (1 can't keep one yet)").waitFor({ timeout: 5000 });
      await settle(400);
      await shot("site-displays-logo");
    });
    await page.getByTestId("site-tab-devices").click();
    await settle(200);
  } finally {
    screensStub.stop();
    await ctl(stub.url, { reset: true });
  }
}
