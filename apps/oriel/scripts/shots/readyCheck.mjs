// Shots of the "Check Ready" check (see scripts/shots.mjs for `ctx`; the stub's answers:
// test/stub/routes/ready.mjs): all clear, with problems, in a narrow window, and where a
// finding's buttons lead.
import { readyStub } from "../../test/stub/routes/ready.mjs";

export default async function ({ page, w, h, settle, shot, step, esc }) {
  const open = async () => {
    await page.getByTestId("ready-check").click();
    await page.getByTestId("ready-dialog").getByRole("heading").first().waitFor({ timeout: 5000 });
    await settle(300);
  };
  try {
    await step("ready check: all clear", async () => {
      await open();
      await shot("ready-clear");
    });
    await step("ready check: problems after Check again", async () => {
      readyStub.mode = "problems";
      await page.getByTestId("ready-again").click();
      await page.getByRole("region", { name: "Problems" }).waitFor({ timeout: 5000 });
      await settle(300);
      await shot("ready-problems");
    });
    await step("ready check: narrow window", async () => {
      await page.setViewportSize({ width: 480, height: 720 });
      await settle(300);
      await shot("ready-narrow");
      await page.setViewportSize({ width: w, height: h });
    });
    await step("ready check: Show goes to the item", async () => {
      await page.getByRole("region", { name: "Problems" }).getByRole("button", { name: "Show" }).nth(1).click();
      await page.getByTestId("ready-dialog").waitFor({ state: "detached", timeout: 5000 });
      await settle(500);
      await shot("ready-show-item");
    });
    await step("ready check: Screens", async () => {
      await open();
      await page.getByRole("region", { name: "Problems" }).getByRole("button", { name: "Screens" }).click();
      await settle(600);
      await shot("ready-to-screens");
    });
  } finally {
    readyStub.mode = "clear";
    await page.setViewportSize({ width: w, height: h });
    await esc();
  }
}
