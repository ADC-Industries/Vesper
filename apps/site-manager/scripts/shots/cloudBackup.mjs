// Shots of Cloud backup (see scripts/shots.mjs for `ctx`) on the stub's presets
// (test/stub/cloudBackup.mjs): nothing set, a Google Drive added in its two steps and chosen, the
// form of every kind of storage, a location pointed elsewhere while in use, transfers paused, the
// recovery file, the site's backups, songs left out of the backup, copying with a warning, a machine just removed (change the
// keys), storage that refuses the sign-in or is gone, the backup program missing, a copy failing
// now (banner, tab dot), copies late, "Test my backup" running (started by the button), its good
// report and a report with problems (file lists).
export default async function ({ page, stub, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true });
  const open = async () => {
    await reopen("cloud");
    await settle(400);
  };
  try {
    const card = async (id, name) => {
      await page.getByTestId(id).evaluate((el) => el.scrollIntoView({ block: "start" }));
      await settle(200);
      await shot(name);
    };
    await step("site cloud backup: empty, a Google Drive added in two steps, chosen, saved", async () => {
      await ctl("site", { access: "open", cloud: "empty" });
      await open();
      await page.getByTestId("storage-empty").waitFor({ timeout: 5000 });
      await shot("site-cloud-empty");
      const form = page.getByTestId("storage-form");
      await page.getByRole("button", { name: "Add storage…" }).click();
      await form.getByLabel("Name").fill("Church Google Drive");
      await card("storage-card", "site-cloud-drive-new");
      // Step 1 opens Google's page (a popup in the shots' browser: closed again).
      const popup = page.context().waitForEvent("page", { timeout: 5000 }).catch(() => null);
      await page.getByRole("button", { name: "Open Google's page" }).click();
      const p = await popup;
      if (p) await p.close();
      await page.getByTestId("storage-drive-link").waitFor({ timeout: 5000 });
      await page.getByLabel("The address your browser ended on").fill("http://127.0.0.1:53682/?state=synthetic&code=4/0AbSyntheticCode");
      await card("storage-card", "site-cloud-drive-step2");
      await page.getByRole("button", { name: "Finish sign-in" }).click();
      await page.getByTestId("storage-location").getByText("Works", { exact: false }).waitFor({ timeout: 5000 });
      await card("storage-card", "site-cloud-drive-done");
      await page.getByText("Back up each night").click();
      await card("cloud-what", "site-cloud-drive-chosen");
      await page.getByTestId("cloud-apply").getByRole("button", { name: "Save" }).click();
      await page.getByTestId("cloud-where").getByText("Church Google Drive", { exact: false }).waitFor({ timeout: 5000 });
    });
    await step("site cloud backup: storage forms, a location changed, transfers paused, the recovery file", async () => {
      await ctl("site", { cloud: "s3" });
      await open();
      await page.getByTestId("cloud-where").getByText("grace-chapel-backup", { exact: false }).waitFor({ timeout: 5000 });
      await shot("site-cloud-s3");
      await card("storage-card", "site-cloud-storage");
      const form = page.getByTestId("storage-form");
      await page.getByRole("button", { name: "Add storage…" }).click();
      for (const [kind, name] of [["S3 storage", "s3"], ["Network share", "smb"], ["Folder", "folder"], ["Other (rclone)", "rclone"]]) {
        await form.getByText(kind, { exact: true }).click();
        if (name === "smb") await form.getByRole("button", { name: "Add", exact: true }).click();
        await card("storage-form", `site-cloud-form-${name}`);
      }
      await form.getByRole("button", { name: "Cancel" }).click();
      const row = page.getByTestId("storage-location").filter({ hasText: "Offsite S3" });
      await row.getByRole("button", { name: "Change…" }).click();
      await form.getByLabel("Bucket").fill("grace-chapel-backup-2");
      await card("storage-form", "site-cloud-change-moved");
      await form.getByRole("button", { name: "Cancel" }).click();
      await page.getByRole("button", { name: "Pause transfers" }).click();
      await page.getByTestId("storage-hold").waitFor({ timeout: 5000 });
      await page.getByRole("button", { name: "Save recovery file…" }).click();
      await page.getByTestId("storage-recovery").getByLabel("Passphrase", { exact: true }).fill("synthetic words");
      await card("storage-card", "site-cloud-paused-recovery");
      await card("site-backups", "site-cloud-site-backups");
    });
    await step("site cloud backup: no passphrase for the nightly exports, so no songs in it", async () => {
      const pass = (method) => fetch(`${stub.url}/api/v1/codex/export/passphrase`, { method, body: method === "PUT" ? "{}" : undefined });
      await pass("DELETE");
      await ctl("site", { cloud: "s3" });
      await open();
      await page.getByTestId("cloud-export-gap").waitFor({ timeout: 5000 });
      await shot("site-cloud-export-gap");
      await pass("PUT");
    });
    await step("site cloud backup: copying with a warning, a machine removed", async () => {
      await ctl("site", { cloud: "warning", revoked: "Old Stage PC" });
      await open();
      await page.getByTestId("cloud-warning").first().waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-rotate").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-warning");
      await page.getByTestId("cloud-machines").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-warning-machines");
    });
    await step("site cloud backup: the storage refuses the sign-in, or is gone; a plan unread", async () => {
      await ctl("site", { reset: true });
      await ctl("site", { access: "open", cloud: "refused" });
      await open();
      await page.getByTestId("storage-location").getByText("The sign-in was refused", { exact: false }).waitFor({ timeout: 5000 });
      await shot("site-cloud-refused");
      await card("cloud-machines", "site-cloud-plan-error");
      await card("storage-card", "site-cloud-refused-storage");
      await card("cloud-settings-warning", "site-cloud-settings-copies");
      await ctl("site", { cloud: "gone" });
      await open();
      await page.getByTestId("cloud-location-error").waitFor({ timeout: 5000 });
      await shot("site-cloud-location-gone");
    });
    await step("site cloud backup: program missing", async () => {
      await ctl("site", { reset: true });
      await ctl("site", { cloud: "missing" });
      await open();
      await page.getByTestId("cloud-missing").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-cloud-missing");
    });
    await step("site cloud backup: a copy failing, copies late", async () => {
      await ctl("site", { reset: true });
      await ctl("site", { access: "open", cloud: "failing" });
      await open();
      await page.getByTestId("cloud-alert").waitFor({ timeout: 5000 });
      await page.getByTestId("nav-cloud").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-failing");
      await ctl("site", { cloud: "late" });
      await open();
      await page.getByTestId("cloud-alert").getByText("late", { exact: false }).first().waitFor({ timeout: 5000 });
      await settle(300);
      await shot("site-cloud-late");
      await page.getByTestId("cloud-what").scrollIntoViewIfNeeded();
      await settle(200);
      await shot("site-cloud-late-setting");
    });
    await step("site cloud backup: Test my backup", async () => {
      await ctl("site", { cloud: "s3" });
      await open();
      await page.getByTestId("cloud-test").scrollIntoViewIfNeeded();
      await page.getByTestId("cloud-test-never").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test").getByRole("button", { name: "Test my backup" }).click();
      await page.getByTestId("cloud-test-running").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test-running").evaluate((el) => el.scrollIntoView({ block: "center" }));
      await settle(300);
      await shot("site-cloud-test-started");
      await ctl("site", { cloud: "checking" });
      await open();
      await page.getByTestId("cloud-test-running").getByText("Checking copy 3 of 4").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test-running").evaluate((el) => el.scrollIntoView({ block: "center" }));
      await settle(300);
      await shot("site-cloud-test-running");
      await ctl("site", { cloud: "goodReport" });
      await open();
      await page.getByTestId("cloud-test-report").waitFor({ timeout: 5000 });
      await page.getByTestId("cloud-test").scrollIntoViewIfNeeded();
      await settle(300);
      await shot("site-cloud-test-good");
      await ctl("site", { cloud: "badReport" });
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
    await step("the media library in the cloud: off, on, problems, turned off, after a restore", async () => {
      const lib = page.getByTestId("cloud-library");
      const show = async (preset, text, name) => {
        await ctl("site", { cloud: "s3", cloudLibrary: preset });
        await open();
        await lib.getByText(text, { exact: false }).first().waitFor({ timeout: 5000 });
        await card("cloud-library", name);
      };
      await show("off", "For a server with a small disk", "site-cloud-library-off");
      await lib.getByText("Keep the media library in the cloud", { exact: true }).click();
      await lib.getByText("Choose where the files go", { exact: false }).waitFor({ timeout: 5000 });
      await card("cloud-library", "site-cloud-library-choose");
      await lib.getByLabel("Where the library goes").selectOption({ index: 1 });
      await lib.getByRole("button", { name: "Save media library" }).click();
      await lib.getByText("Only in the cloud", { exact: true }).waitFor({ timeout: 5000 });
      await show("on", "Winter Lights Loop", "site-cloud-library-on");
      await lib.getByText("Keep the media library in the cloud", { exact: true }).click();
      await lib.getByRole("button", { name: "Save media library" }).click();
      await page.getByRole("dialog").getByText("come back to this server first", { exact: false }).waitFor({ timeout: 5000 });
      await shot("site-cloud-library-turn-off");
      await page.getByRole("dialog").getByRole("button", { name: "Turn off" }).click();
      await lib.getByText("the files are coming back", { exact: false }).waitFor({ timeout: 5000 });
      await show("problem", "gone or damaged", "site-cloud-library-problem");
      await show("copiesLeft", "Every file is on this server again", "site-cloud-library-copies");
      await lib.getByRole("button", { name: "Delete the copies in the cloud…" }).click();
      await shot("site-cloud-library-delete");
      await page.getByRole("dialog").getByRole("button", { name: "Delete the copies" }).click();
      await show("takeOver", "restored from another one's backup", "site-cloud-library-restored");
      await lib.getByRole("button", { name: "This server replaces the old one…" }).click();
      await shot("site-cloud-library-take-over");
      await page.getByRole("dialog").getByRole("button", { name: "Yes, it replaces the old one" }).click();
      await page.getByTestId("cloud-library-take-over").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("site cloud backup: an operator PC", async () => {
      await ctl("site", { access: "operatorPcs", cloud: "s3" });
      await open();
      await page.getByTestId("cloud-admin-only").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("site-cloud-operator");
    });
  } finally {
    await ctl("site", { reset: true });
  }
}
