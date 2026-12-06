// Shots of the clear group editor (the Show page's bottom bin, Clear Groups tab; see
// scripts/shots.mjs for `ctx`): made-up groups (test/stub/routes/clearGroups.mjs), the first
// selected with what it clears in order, a tinted one with its icon, and the status panel that
// runs them with its Edit… link.
import { clearGroupsStub } from "../../test/stub/routes/clearGroups.mjs";

export default async function ({ page, settle, shot, step, stub, w, h }) {
  const changed = () => stub.push({ type: "documentChanged", kind: "clearGroup", id: "c1ea0000-0000-4000-8000-000000000001", change: "changed" });
  clearGroupsStub.start();
  changed();
  try {
    await settle(400);
    await step("clear groups tab", async () => {
      await page.getByRole("tab", { name: "Clear Groups" }).click();
      await page.getByTestId("clear-groups-panel").waitFor({ timeout: 5000 });
      await settle(400);
      await page.mouse.move(w - 5, h - 5);
      await shot("clear-groups");
    });
    await step("a tinted group", async () => {
      await page.getByTestId("clear-group-row").filter({ hasText: "Lyrics Off" }).click();
      await settle(400);
      await shot("clear-groups-tinted");
    });
    await step("status panel", async () => {
      await page.locator(".conn .pill").click();
      await settle(400);
      await shot("clear-groups-status");
      await page.keyboard.press("Escape");
    });
  } finally {
    await page.getByRole("tab", { name: "Media" }).click().catch(() => {});
    clearGroupsStub.stop();
    changed();
    await settle(300);
  }
}
