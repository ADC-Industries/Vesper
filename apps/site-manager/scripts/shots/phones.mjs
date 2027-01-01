// Shots of the site's phones in Devices (see scripts/shots.mjs for `ctx`), on the synthetic ones
// of apps/oriel/test/stub/phones.mjs: the list with phones, the Phones & tablets filter, a phone's details
// (its mixes, its end date), one waiting for its code, a new code for a paired one (asked
// first), archived and brought back, renamed, the Remove confirmation; Add a device ▸ A phone
// with its code, then paired; a browser for an in-ear mix; the sound desk off; and what an operator may do.
export default async function ({ page, go, reopen, ctl, settle, shot, step }) {
  await ctl("site", { reset: true });
  await ctl("site", { local: true, phones: "start" });
  // (By its whole name: "Drums" is also the name of a mix some have.)
  const row = (name) => page.getByTestId("site-device").filter({ has: page.getByText(name, { exact: true }) });
  const panel = page.getByTestId("device-details");
  const details = async (name) => {
    const b = row(name).getByRole("button", { name: "Details" });
    if ((await b.getAttribute("aria-expanded")) !== "true") await b.click();
    await page.getByTestId("phone-details").waitFor({ timeout: 5000 });
  };
  const seen = async (name) => {
    await panel.scrollIntoViewIfNeeded();
    await settle(300);
    await shot(name);
  };
  const status = async (name, want) => {
    const cell = row(name).locator("td.status");
    await cell.getByText(want).waitFor({ timeout: 5000 });
  };
  try {
    await reopen("devices");
    await step("phones: rows of the list, with a filter", async () => {
      await row("Drums").waitFor({ timeout: 5000 });
      await shot("phones-all");
      await page.getByTestId("device-filters").getByRole("radio", { name: /^Phones & tablets / }).click();
      if ((await page.getByTestId("site-device").count()) !== 8) throw new Error("the Phones & tablets filter doesn't show the 7 phones and the browser");
      await status("Drums", "Connected");
      await status("New singer", "Waiting for its code");
      await status("Spare phone", "Its code ran out");
      await status("Sub guitar", "Archived");
      await settle(300);
      await shot("phones-filter");
    });
    await step("phones: details", async () => {
      await details("Guest vocal");
      const mixes = await panel.getByTestId("phone-mixes").textContent();
      if (mixes !== "In-ear mix: Keys (given in Cantor | Live).") throw new Error(mixes);
      await seen("phones-details");
      await panel.getByRole("button", { name: "No end date" }).click();
      await panel.getByText("No date: it works until someone archives or removes it.").waitFor({ timeout: 5000 });
    });
    await step("phones: a new code for a paired one asks first", async () => {
      await details("Keys");
      await panel.getByRole("button", { name: "New code" }).click();
      await settle(300);
      await shot("phones-new-code-ask");
      await page.getByRole("dialog").getByRole("button", { name: "New code" }).click();
      await panel.getByTestId("phone-code").waitFor({ timeout: 5000 });
      await status("Keys", "Waiting for its code");
      await seen("phones-new-code");
      await panel.getByRole("button", { name: "Done" }).click();
    });
    await step("phones: archive, bring back", async () => {
      await details("Drums");
      await panel.getByRole("button", { name: "Archive" }).click();
      await status("Drums", "Archived");
      await seen("phones-archived");
      await panel.getByRole("button", { name: "Bring back" }).click();
      await status("Drums", "Last seen");
    });
    await step("phones: rename, remove", async () => {
      await panel.getByRole("button", { name: "Rename" }).click();
      const name = page.getByRole("textbox", { name: "Device name" });
      await name.fill("Drum kit");
      await name.press("Enter");
      await row("Drum kit").waitFor({ timeout: 5000 });
      await panel.getByRole("button", { name: "Remove from site…" }).click();
      await settle(300);
      await shot("phones-remove");
      await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
      await row("Drum kit").waitFor({ state: "detached", timeout: 5000 });
    });
    await step("phones: add one", async () => {
      await page.getByRole("button", { name: "Add a device", exact: true }).click();
      const card = page.getByTestId("add-phone");
      await card.getByRole("textbox").fill("Bass");
      await card.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("phones-add");
      await card.getByRole("button", { name: "Show its code" }).click();
      await card.getByTestId("phone-code").waitFor({ timeout: 5000 });
      await card.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("phones-add-code");
      await ctl("site", { phones: { paired: "Bass" } });
      await card.getByText("Bass is paired.").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("phones-add-paired");
      await card.getByRole("button", { name: "Done" }).click();
    });
    await step("phones: a browser for an in-ear mix", async () => {
      const card = page.getByTestId("add-browser");
      await card.getByRole("textbox").fill("Keys tablet");
      await card.getByRole("button", { name: "Show its code" }).click();
      await card.getByText("/mix/").waitFor({ timeout: 5000 });
      await card.scrollIntoViewIfNeeded();
      await settle(300);
      await shot("phones-add-browser");
      await card.getByRole("button", { name: "Done" }).click();
      await details("Bass tablet");
      const packs = await panel.getByTestId("phone-mixes").textContent();
      if (packs !== "Sets In-ear pack 3 (given in Cantor | Live).") throw new Error(packs);
      await seen("phones-browser-details");
    });
    await step("phones: the sound desk off", async () => {
      await ctl("site", { phones: "deskOff" });
      await reopen("devices");
      await details("Drums");
      const mixes = await panel.getByTestId("phone-mixes").textContent();
      if (!mixes.includes("the sound desk isn't running")) throw new Error(mixes);
      await seen("phones-desk-off");
    });
    await step("phones: what an operator may do", async () => {
      await ctl("site", { local: false, access: "operatorPcs", phones: "start" });
      await reopen("devices");
      await details("Drums");
      if (await panel.getByRole("button").count()) throw new Error("an operator is offered a change of a paired phone");
      await seen("phones-operator");
      await details("New singer");
      await panel.getByRole("button", { name: "New code" }).waitFor({ timeout: 5000 });
    });
  } finally {
    await ctl("site", { reset: true });
    await ctl("site", { local: true });
    await go("devices");
  }
}
