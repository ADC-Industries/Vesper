// Shots of Devices with machines reached over the site's link (see scripts/shots.mjs for
// `ctx`; the stub's "link" preset in apps/oriel/test/stub/routes/site.mjs): the site's need above the
// list, a PC's link with its last test, a campus box's slow link (IDN's reasons in words);
// "Test link" on the PC (running, then its result), and on the busy box (refused plainly).
// Add a device ▸ Off-site join: without a public address (it says so), with one (made:
// the token shown once with its QR code; the list).
export default async function ({ page, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true });
  try {
    await step("site devices: link speed and test", async () => {
      await ctl("site", { access: "open", link: true });
      await reopen("devices");
      await page.getByTestId("site-link-need").waitFor({ timeout: 5000 });
      const youth = page.getByTestId("device-details");
      await page.getByTestId("site-device").filter({ hasText: "Youth Room PC" }).getByRole("button", { name: /^(Services|Details)$/ }).click();
      await youth.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-devices-link");
      await youth.getByRole("button", { name: "Test link" }).click();
      await youth.getByTestId("device-link-test").getByText("Testing the link", { exact: false }).waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-devices-link-testing");
      await youth.getByTestId("device-link-test").getByText("Tested", { exact: false }).waitFor({ timeout: 10000 });
      await settle(200);
      await shot("site-devices-link-tested");
      await page.getByTestId("site-device").filter({ hasText: "Mission Campus Box" }).getByRole("button", { name: /^(Services|Details)$/ }).click();
      const mission = page.getByTestId("device-details");
      await page.getByTestId("device-link-slow").waitFor({ timeout: 5000 });
      await mission.getByRole("button", { name: "Test link" }).click();
      await mission.getByTestId("device-link-refused").waitFor({ timeout: 5000 });
      await mission.scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-devices-link-busy");
    });
    await step("site add a device: off-site join", async () => {
      await ctl("site", { reset: true });
      await ctl("site", { access: "open" });
      await reopen("devices");
      await page.getByRole("button", { name: "Add a device", exact: true }).click();
      await page.getByTestId("add-other").locator("summary").click();
      await page.getByTestId("offsite-blocked").waitFor({ timeout: 5000 });
      await page.getByTestId("offsite-join").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-add-offsite-blocked");
      await ctl("site", { remote: "ddns" });
      await reopen("devices");
      await page.getByRole("button", { name: "Add a device", exact: true }).click();
      await page.getByTestId("add-other").locator("summary").click();
      await page.getByLabel("Machine's name").fill("Youth Room PC");
      await page.getByRole("button", { name: "Make off-site join token" }).click();
      await page.getByTestId("offsite-made").waitFor({ timeout: 5000 });
      await page.getByTestId("offsite-join").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-add-offsite-made");
    });
  } finally {
    await ctl("site", { reset: true });
  }
}
