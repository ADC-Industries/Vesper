// Shots of the macro panel (the Show page's bottom bin, Macros tab; see scripts/shots.mjs for
// `ctx`): made-up macros (test/stub/routes/macros.mjs) as a grid of buttons, a macro's context
// menu and its Add Action submenu, the Action Palette, and the macro editor with its actions; an
// Audio Input action (the Add Action submenu of an input, and its editor: on at −6 dB).
import { macrosStub } from "../../test/stub/routes/macros.mjs";

export default async function ({ page, settle, shot, step, stub, w, h }) {
  const changed = () => stub.push({ type: "documentChanged", kind: "macro", id: "3ac70000-0000-4000-8000-000000000001", change: "changed" });
  // A menu item by its label (its accessible name ends with the shortcut, if any).
  const esc = (t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const item = (name) => {
    const re = new RegExp(`^${esc(name)}( |$)`);
    return page.getByRole("menuitem", { name: re }).or(page.getByRole("menuitemcheckbox", { name: re })).first();
  };
  const button = (name) => page.getByTestId("macro-button").filter({ hasText: name });
  macrosStub.start();
  changed();
  try {
    await settle(400);
    await step("macros tab", async () => {
      await page.getByRole("tab", { name: "Macros" }).click();
      await page.getByTestId("macros-panel").waitFor({ timeout: 5000 });
      await settle(400);
      if ((await page.getByTestId("macro-button").count()) !== 6) throw new Error("the six made-up macros are not shown");
      await page.mouse.move(w - 5, h - 5);
      await shot("macros");
    });
    await step("a collection", async () => {
      await page.getByTestId("macro-collection").filter({ hasText: "Sunday" }).click();
      await settle(300);
      if ((await page.getByTestId("macro-button").count()) !== 3) throw new Error("Sunday doesn't hold three macros");
      await shot("macros-collection");
      await page.getByRole("button", { name: "All Macros" }).click();
      await settle(300);
    });
    await step("context menu", async () => {
      await button("Walk-in").click({ button: "right" });
      await settle(300);
      for (const name of ["Add To", "Move To", "Rename…", "Change Color", "Change Icon…", "Trigger on Startup", "Add Action", "Add Media Action", "Cut", "Copy", "Paste", "Duplicate", "Delete"]) {
        if (!(await item(name).isVisible())) throw new Error(`no ${name} in the macro menu`);
      }
      await shot("macros-menu");
      await item("Add Action").hover();
      await settle(400);
      await shot("macros-add-action");
      await item("Add Media Action").hover();
      await settle(400);
      await shot("macros-add-media");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Escape");
      await settle(300);
    });
    await step("macro editor", async () => {
      await button("Walk-in").click({ button: "right" });
      await settle(300);
      await item("Edit Actions…").click();
      await page.getByTestId("macro-editor").waitFor({ timeout: 5000 });
      await settle(400);
      await page.getByTestId("action-row").nth(3).locator(".sum").click();
      await settle(300);
      await page.mouse.move(w - 5, h - 5);
      await shot("macros-editor");
    });
    await step("action palette", async () => {
      await page.getByTestId("macro-grid").focus();
      await page.keyboard.press("Alt+a");
      await page.getByTestId("action-palette").waitFor({ timeout: 5000 });
      await page.keyboard.type("timer");
      await settle(300);
      await shot("macros-palette");
      await page.keyboard.press("Escape");
      await settle(200);
    });
    await step("audio input action", async () => {
      await button("Service Start").click({ button: "right" });
      await settle(300);
      await item("Add Action").hover();
      await settle(300);
      await item("Audio Input").hover();
      await settle(300);
      await item("Pulpit mic").hover();
      await settle(300);
      await item("On").hover();
      await settle(300);
      if (!(await item("Set level…").isVisible())) throw new Error("no Set level… for the audio input");
      await shot("macros-add-audio-input");
      for (let i = 0; i < 4; i++) await page.keyboard.press("Escape");
      await settle(300);
      await button("Service Start").click({ button: "right" });
      await settle(300);
      await item("Edit Actions…").click();
      await page.getByTestId("macro-editor").waitFor({ timeout: 5000 });
      await settle(400);
      await page.getByTestId("action-row").nth(2).locator(".sum").click();
      await settle(300);
      await page.getByText("Stays on until turned off").scrollIntoViewIfNeeded();
      await page.mouse.move(w - 5, h - 5);
      await settle(200);
      await shot("macros-editor-audio-input");
      await page.keyboard.press("Escape");
      await settle(200);
    });
  } finally {
    await page.keyboard.press("Escape").catch(() => {});
    await page.getByRole("tab", { name: "Media" }).click().catch(() => {});
    macrosStub.stop();
    changed();
    await settle(300);
  }
}
