// Shots of Site ▸ Cloud backup (see scripts/shots.mjs for `ctx`) on the stub's presets
// (test/stub/cloudBackup.mjs): nothing set (Google Drive chosen, step 1), Drive step 2 after
// "Open Google's page" with the address pasted, S3 storage set with copies done, copying with a
// warning (a file too large for the hours, a failed copy waiting to be tried again, an offline
// machine, the site job with nothing to copy), a machine just removed (rotate the keys), the
// backup program missing, a copy failing now (banner, tab dot), copies late, "Test my backup"
// running (started by the button), its good report and a report with problems (file lists).
const ctl = (url, body) => fetch(`${url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, openPage, settle, shot, step, stub }) {
  await ctl(stub.url, { reset: true });
  const open = async () => {
    await openPage("Library");
    await openPage("Site");
    await page.getByTestId("site-tab-cloud").click();
    await settle(400);
  };
  try {
    await step("site cloud backup: empty, Drive steps 1 and 2", async () => {
      await ctl(stub.url, { access: "open", cloud: "empty" });
      await open();
      await page.getByTestId("cloud-drive-steps").waitFor({ timeout: 5000 });
      await shot("site-cloud-empty");
      // Step 1 opens Google's page (a popup in the shots' browser: closed again).
      const popup = page.context().waitForEvent("page", { timeout: 5000 }).catch(() => null);
      await page.getByRole("button", { name: "Open Google's page" }).click();
      const p = await popup;
      if (p) await p.close();
      await page.getByTestId("cloud-drive-link").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-drive-step1");
      await page.getByLabel("The address your browser ended on").fill("http://127.0.0.1:53682/?state=synthetic&code=4/0AbSyntheticCode");
      await settle(200);
      await shot("site-cloud-drive-step2");
      await page.getByRole("button", { name: "Finish sign-in" }).click();
      await page.getByTestId("cloud-where").getByText("Google Drive (signed in)").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-drive-done");
    });
    await step("site cloud backup: S3 set, copying with a warning, a machine removed", async () => {
      await ctl(stub.url, { cloud: "s3" });
      await open();
      await page.getByTestId("cloud-where").getByText("grace-chapel-backup", { exact: false }).waitFor({ timeout: 5000 });
      await shot("site-cloud-s3");
      await page.getByTestId("cloud-where-card").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-s3-form");
      await ctl(stub.url, { cloud: "warning", revoked: "Old Stage PC" });
      await open();
      await page.getByTestId("cloud-warning").first().waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-rotate").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-warning");
      await page.getByTestId("cloud-machines").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-warning-machines");
    });
    await step("site cloud backup: sign-in from another machine, settings copies, a plan unread", async () => {
      await ctl(stub.url, { reset: true });
      await ctl(stub.url, { access: "open", cloud: "signin" });
      await open();
      await page.getByTestId("cloud-sign-in-error").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-sign-in-error");
      await page.getByTestId("cloud-machines").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-plan-error");
      await page.getByTestId("cloud-settings-warning").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-settings-copies");
    });
    await step("site cloud backup: program missing", async () => {
      await ctl(stub.url, { reset: true });
      await ctl(stub.url, { cloud: "missing" });
      await open();
      await page.getByTestId("cloud-missing").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-cloud-missing");
    });
    await step("site cloud backup: a copy failing, copies late", async () => {
      await ctl(stub.url, { reset: true });
      await ctl(stub.url, { access: "open", cloud: "failing" });
      await open();
      await page.getByTestId("cloud-alert").waitFor({ timeout: 5000 });
      await page.getByTestId("site-tab-cloud-dot").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-failing");
      await ctl(stub.url, { cloud: "late" });
      await open();
      await page.getByTestId("cloud-alert").getByText("late", { exact: false }).first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-late");
      await page.getByTestId("cloud-what").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-late-setting");
    });
    await step("site cloud backup: Test my backup", async () => {
      await ctl(stub.url, { cloud: "s3" });
      await open();
      await page.getByTestId("cloud-test").scrollIntoViewIfNeeded();
      await page.getByTestId("cloud-test-never").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test").getByRole("button", { name: "Test my backup" }).click();
      await page.getByTestId("cloud-test-running").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test-running").evaluate((el) => el.scrollIntoView({ block: "center" }));
      await settle(300);
      await shot("site-cloud-test-started");
      await ctl(stub.url, { cloud: "checking" });
      await open();
      await page.getByTestId("cloud-test-running").getByText("Checking copy 3 of 4").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test-running").evaluate((el) => el.scrollIntoView({ block: "center" }));
      await settle(300);
      await shot("site-cloud-test-running");
      await ctl(stub.url, { cloud: "goodReport" });
      await open();
      await page.getByTestId("cloud-test-report").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-cloud-test-good");
      await ctl(stub.url, { cloud: "badReport" });
      await open();
      await page.getByTestId("cloud-test-report").getByText("2 of 4 copies have problems").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-cloud-test-bad");
      // The missing list's end: IDN lists 50 of the 62, "and 12 more".
      const list = page.getByTestId("cloud-test-paths").first();
      await list.evaluate((el) => (el.scrollTop = el.scrollHeight));
      await list.scrollIntoViewIfNeeded();
      await page.getByTestId("cloud-test-report").getByText("and 12 more").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-cloud-test-bad-more");
    });
    await step("site cloud backup: an operator PC", async () => {
      await ctl(stub.url, { access: "operatorPcs", cloud: "s3" });
      await open();
      await page.getByTestId("cloud-admin-only").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-cloud-operator");
    });
  } finally {
    await ctl(stub.url, { reset: true });
  }
}
