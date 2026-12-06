// Shots of File ▸ Send to… (see scripts/shots.mjs for `ctx`; the stub's routes/packages.mjs,
// made-up names only): the server cards (one online: the stub asked as `localhost` answers as
// "Hall (stub)"; one offline at a documentation address), the target's collections, the
// conflict asked (Replace first), all answered, and the toast after the import there. The
// remembered targets and the key are put in Oriel's storage for the shots and taken out again.
const HALL = "a7b6c5d4-1111-4222-8333-944455566677";

export default async function ({ page, settle, shot, step, esc }) {
  const port = new URL(page.url()).port;
  await page.evaluate(
    ([hall, port]) => {
      localStorage.setItem(
        "oriel.pref.sendTargets",
        JSON.stringify([
          { id: hall, name: "Hall (stub)", baseUrl: `http://localhost:${port}` },
          { id: "c0c1c2c3-1111-4222-8333-944455566677", name: "Chapel", baseUrl: "http://192.0.2.10:5555" },
        ]),
      );
      localStorage.setItem(`oriel.token.${hall}`, "stub-key");
    },
    [HALL, port],
  );
  const dialog = () => page.locator(".ui-dialog");
  try {
    await step("send to: targets", async () => {
      await page.locator(".oriel .logo").click();
      await settle(150);
      await page.locator(`[data-cat="0"]`).hover();
      await settle(150);
      await page.getByRole("menu").getByRole("menuitem", { name: "Send to…", exact: true }).click();
      await page.getByTestId("send-targets").waitFor({ timeout: 5000 });
      await settle(2200);
      await shot("send-to-targets");
    });
    await step("send to: collection", async () => {
      await dialog().getByRole("button", { name: /Hall \(stub\)/ }).click();
      await page.getByTestId("send-collections").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("send-to-collection");
    });
    await step("send to: conflicts", async () => {
      await dialog().getByRole("button", { name: "Send", exact: true }).click();
      await page.getByTestId("send-collisions").waitFor({ timeout: 8000 });
      await settle(300);
      await shot("send-to-conflict");
      await dialog().getByRole("button", { name: "Replace all", exact: true }).click();
      await settle(300);
      await shot("send-to-answered");
    });
    await step("send to: done", async () => {
      await dialog().getByRole("button", { name: "Import There", exact: true }).click();
      await settle(800);
      await shot("send-to-done");
    });
  } finally {
    await esc();
    await page.evaluate((hall) => {
      localStorage.removeItem("oriel.pref.sendTargets");
      localStorage.removeItem(`oriel.token.${hall}`);
    }, HALL);
  }
}
