// Shots of the media library's items in the Library (lane LIB-UI; see scripts/shots.mjs for
// `ctx`): Booth A's images with their states ("Not on this box", "Fetching", "Needs a choice",
// "File missing"), a file that needs a choice with its Previous versions and the choice prompt,
// the Duplicates screen (suggested keeper, another copy picked, a group merged with the share's
// copy refused, then empty), a relink that meets a change made elsewhere (the prompt, Overwrite,
// the Undo bar) and a version's restore that does. The stub's routes: test/stub/routes/library.mjs.

const ctl = (url, body) => fetch(`${url}/api/v1/__stub/library`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, stub, openPage, shot, settle, step }) {
  await ctl(stub.url, { reset: true, role: "normal" });
  stub.push({ type: "codexChanged", parts: ["status", "collections", "media"] });
  await openPage("Library");
  await settle(800);
  const where = page.getByRole("navigation", { name: "Library" });
  const node = (name) => where.locator(".node", { hasText: name }).first();
  const tile = (name) => page.locator(".what .tile", { hasText: name }).first();
  const dialog = () => page.getByRole("dialog");
  const dialogButton = (name) => dialog().getByRole("button", { name, exact: typeof name === "string" });

  await step("item states", async () => {
    await node("Images").click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-item-states");
  });

  await step("needs a choice", async () => {
    await tile("Warm Glow").click();
    await settle(800);
    await page.mouse.move(5, 300);
    await shot("page-library-needs-choice");
    await page.getByRole("button", { name: "Choose which to keep…" }).click();
    await settle(300);
    await shot("page-library-needs-choice-prompt");
    await dialogButton("Cancel").click();
    await settle(200);
  });

  await step("duplicates", async () => {
    await page.locator(".what").getByRole("button", { name: "Duplicates…" }).click();
    await settle(800);
    await shot("page-library-duplicates");
    // Another copy picked to keep in the first group.
    await dialog().locator(".group").first().locator(".copy").nth(1).click();
    await settle(200);
    await shot("page-library-duplicates-picked");
    await dialog().locator(".group").first().getByRole("button", { name: "Merge" }).click();
    await settle(600);
    await shot("page-library-duplicates-merged");
    await dialogButton(/Merge all shown/).click();
    await settle(600);
    await shot("page-library-duplicates-all");
    await dialogButton("Close").click();
    await settle(200);
    await ctl(stub.url, { duplicates: "none" });
    await page.locator(".what").getByRole("button", { name: "Duplicates…" }).click();
    await settle(600);
    await shot("page-library-duplicates-empty");
    await dialogButton("Close").click();
    await settle(200);
  });

  await step("relink meets a change made elsewhere", async () => {
    await ctl(stub.url, { relinkConflict: true });
    await page.locator(".what").getByRole("radio", { name: /Missing/ }).click();
    await settle(300);
    await page.locator(".what .tile", { hasText: "Old Countdown" }).first().click().catch(() => page.locator(".what .tile").first().click());
    await settle(500);
    await page.getByRole("button", { name: "Relink…" }).click();
    await settle(600);
    const relink = page.getByRole("dialog", { name: /^Relink/ });
    await relink.locator(".tile").first().click();
    await settle(200);
    await relink.getByRole("button", { name: "Use this file" }).click();
    await settle(600);
    await shot("page-library-relink-conflict");
    await page.getByRole("dialog", { name: "Changed elsewhere meanwhile" }).getByRole("button", { name: "Overwrite" }).click();
    await settle(600);
    await page.mouse.move(5, 300);
    await shot("page-library-overwrite-undo");
    await page.getByTestId("overwrite-undo").getByRole("button", { name: "Give theirs back" }).click();
    await settle(400);
    await page.locator(".what").getByRole("radio", { name: "All" }).click();
    await settle(300);
  });

  await step("a version's restore meets a change made elsewhere", async () => {
    await ctl(stub.url, { restoreConflict: true });
    await tile("Blue Dawn").click();
    await settle(800);
    await page.getByTestId("previous-versions").getByRole("button", { name: "Restore" }).first().click();
    await settle(500);
    await shot("page-library-restore-conflict");
    await dialogButton("Load their copy").click();
    await settle(400);
  });

  await step("back to All songs", async () => {
    await ctl(stub.url, { reset: true, role: "normal" });
    stub.push({ type: "codexChanged", parts: ["status", "collections", "media"] });
    await node("All songs").click();
    await settle(300);
  });
}
