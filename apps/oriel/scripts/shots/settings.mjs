// Shots of the Settings page (see scripts/shots.mjs for `ctx`): General with This server's
// startup-macros switch (off, then on) and Oriel's settings backup (test/stub/routes/site.mjs keeps what Oriel saved), Captions (and a model downloading,
// routes/captions.mjs's stub control), Network & IDN (with Control
// surfaces: listening, and a port that can't be opened, test/stub/routes/settings.mjs), CCLI (no
// licence number yet, the imported songs' one offered; the watcher's switch is the desktop app's,
// see songselectWatch.mjs), Keyboard and About.
// Settings is a page (`#/settings`): Esc stays on it, Close goes back.
const captions = (url, body) => fetch(`${url}/api/v1/__stub/captions`, { method: "POST", body: JSON.stringify(body) });

export default async function ({ page, stub, settle, shot, step }) {
  await page.keyboard.press("Control+Comma");
  await settle(600);
  try {
    await shot("settings-general");
    await step("settings startup macros on", async () => {
      // General ▸ This server: startup macros switched on for this server.
      await page.getByTestId("startup-macros-switch").click();
      await settle(300);
      await shot("settings-general-startup-macros");
      await page.getByTestId("startup-macros-switch").click();
      await settle(200);
    });
    const nav = page.getByRole("navigation", { name: "Settings sections" });
    await step("settings control surfaces", async () => {
      // Network & IDN ▸ Control surfaces: listening (the stub's start), then a port that can't
      // be opened (the stub refuses ports below 1024), then back.
      await nav.getByRole("button", { name: "Network & IDN", exact: true }).click();
      await settle(300);
      const card = page.getByTestId("control-surfaces");
      await card.scrollIntoViewIfNeeded();
      await shot("settings-control-surfaces");
      const port = card.getByLabel("Port");
      await port.fill("80");
      await card.getByRole("button", { name: "Use this port" }).click();
      await settle(300);
      await shot("settings-control-surfaces-problem");
      await port.fill("50001");
      await card.getByRole("button", { name: "Use this port" }).click();
      await settle(200);
    });
    await step("settings audio inputs", async () => {
      // Audio ▸ Audio inputs: one running and on (its meter moving), one whose device is
      // missing (test/stub/routes/audioInputs.mjs).
      await nav.getByRole("button", { name: "Audio", exact: true }).click();
      await settle(300);
      const card = page.getByTestId("audio-inputs");
      await card.scrollIntoViewIfNeeded();
      if ((await page.getByTestId("audio-input-row").count()) !== 2) throw new Error("the two made-up audio inputs are not shown");
      // Modes: the first On, the second an imported Auto mode (shown, not supported yet).
      const modes = page.getByTestId("audio-input-mode");
      if ((await modes.nth(0).inputValue()) !== "on") throw new Error("the first input's mode is not On");
      const auto = await modes.nth(1).evaluate((s) => s.selectedOptions[0]?.textContent ?? "");
      if (!auto.includes("Auto (not supported yet)")) throw new Error(`the second input's mode reads ${JSON.stringify(auto)}`);
      await settle(500);
      await shot("settings-audio-inputs");
    });
    for (const [name, file] of [
      ["Captions", "settings-captions"],
      ["Network & IDN", "settings-network"],
      ["CCLI", "settings-ccli"],
      ["Keyboard", "settings-keyboard"],
      ["About", "settings-about"],
    ]) {
      await step(`settings ${name}`, async () => {
        await nav.getByRole("button", { name, exact: true }).click();
        await settle(300);
        await shot(file);
        if (file === "settings-captions") {
          // The engine fetching a model: the status says which, the bar how far.
          try {
            await captions(stub.url, { downloading: { model: "small.en", downloaded: 233_000_000, size: 466_000_000 } });
            await settle(400);
            await shot("settings-captions-download");
            // The GPU failed: captions go on on the CPU, the note says why.
            await captions(stub.url, { gpuFailed: true });
            await settle(400);
            await shot("settings-captions-gpu-fallback");
            // The GPU chosen and in use: the warning about frames under the choice.
            await captions(stub.url, { onGpu: true });
            await page.getByTestId("captions-processor").selectOption("gpu");
            await settle(400);
            if (!(await page.getByTestId("captions-gpu-hint").isVisible())) throw new Error("no GPU warning");
            await shot("settings-captions-gpu");
            // The GPU list (asked of the server): Auto, any GPU, and each GPU it found.
            const gpu = page.getByTestId("captions-gpu-device");
            if ((await gpu.locator("option").count()) !== 4) throw new Error("not every GPU choice is offered");
            await gpu.selectOption("1");
            await page.getByTestId("captions-gpu-device").scrollIntoViewIfNeeded();
            await settle(200);
            await shot("settings-captions-gpu-list");
            await page.getByTestId("captions-processor").selectOption("cpu");
            // A GPU chosen elsewhere (not on this machine now): kept and shown, not cleared.
            await captions(stub.url, { gpuDevice: "7" });
            await nav.getByRole("button", { name: "CCLI", exact: true }).click();
            await settle(200);
            await nav.getByRole("button", { name: "Captions", exact: true }).click();
            await settle(500);
            if ((await page.getByTestId("captions-gpu-device").inputValue()) !== "7") throw new Error("the GPU set elsewhere was not kept");
            await page.getByTestId("captions-gpu-device").scrollIntoViewIfNeeded();
            await settle(200);
            await shot("settings-captions-gpu-elsewhere");
          } finally {
            await captions(stub.url, { reset: true });
            await settle(200);
          }
        }
      });
    }
  } finally {
    await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
    await settle(200);
  }
}
