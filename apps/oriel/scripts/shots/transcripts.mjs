// Shots of a sound's and a video's transcript (packages/ui TranscriptDialog; see scripts/shots.mjs for `ctx`)
// from the Show page's Audio and Media tabs: the menu, asking (the model on the server; to download;
// downloading; during a service), under way, paused, read (the line being heard, a search), the
// server that can't make any. Synthetic (test/stub/routes/transcripts.mjs).

export default async function ({ page, stub, settle, shot, esc, step }) {
  const set = (body) => fetch(`${stub.url}/api/v1/__stub/transcripts`, { method: "POST", body: JSON.stringify(body) });
  const dialog = page.getByTestId("transcript");
  const row = page.getByRole("list", { name: "Audio files" }).getByText("Quiet Strings");
  const open = async () => {
    await row.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Transcript…" }).click();
    await dialog.waitFor({ timeout: 3000 });
    await settle(300);
  };
  await step("transcript: the sound's menu", async () => {
    const bin = page.getByTestId("bottom-bin");
    await bin.getByRole("tab", { name: "Audio", exact: true }).click();
    await page.getByRole("list", { name: "Audio bins and audio playlists" }).getByText("Walk-in Music").click();
    await settle(500);
    await row.click({ button: "right" });
    await settle(200);
    await shot("transcript-menu");
    await esc();
  });
  await step("transcript: asking", async () => {
    await open();
    await page.getByTestId("transcript-make").waitFor({ timeout: 3000 });
    await shot("transcript-ask");
    await page.getByLabel("Speech model").selectOption("small.en");
    await page.getByTestId("transcript-needs").waitFor({ timeout: 3000 });
    await shot("transcript-needs-model");
    await page.getByTestId("transcript-download").click();
    await dialog.getByText("Downloading small.en: 42 %").waitFor({ timeout: 3000 });
    await shot("transcript-downloading");
    await esc();
    await set({ downloading: null, busy: "A service is on. Transcripts wait until it is over." });
    await open();
    await page.getByTestId("transcript-busy").waitFor({ timeout: 3000 });
    if (await page.getByTestId("transcript-make").isEnabled()) throw new Error("Make is offered during a service");
    await shot("transcript-service");
    await esc();
    await set({ busy: null });
  });
  await step("transcript: being made, paused, read", async () => {
    await set({ progress: 0.43 });
    await open();
    await page.getByTestId("transcript-make").click();
    await page.getByTestId("transcript-making").getByText("43 %").waitFor({ timeout: 3000 });
    await shot("transcript-making");
    await set({ busy: "A service is on. Transcripts wait until it is over." });
    await dialog.getByText("Paused").waitFor({ timeout: 4000 });
    await shot("transcript-paused");
    await set({ busy: null, progress: 1 });
    await page.getByTestId("transcript-lines").waitFor({ timeout: 4000 });
    await dialog.getByText("welcome").waitFor({ timeout: 3000 });
    await shot("transcript-read");
    await dialog.getByText("They did not make a plan").click();
    await dialog.locator(".line.here").getByText("They did not make a plan").waitFor({ timeout: 3000 });
    await dialog.getByRole("button", { name: "Pause" }).click({ timeout: 3000 });
    await shot("transcript-playing");
    await dialog.getByLabel("Search the text").fill("garden");
    await dialog.getByText("2 lines").waitFor({ timeout: 3000 });
    await shot("transcript-search");
    const [file] = await Promise.all([page.waitForEvent("download", { timeout: 3000 }), page.getByRole("button", { name: "Save as subtitles (SRT)" }).click()]);
    if (file.suggestedFilename() !== "Quiet Strings.srt") throw new Error(`saved as ${file.suggestedFilename()}`);
    await page.getByRole("button", { name: "Delete…" }).click();
    await shot("transcript-delete");
    await page.getByTestId("transcript-delete-confirm").click();
    await page.getByTestId("transcript-form").waitFor({ timeout: 3000 });
    await esc();
  });
  await step("transcript: a server that can't", async () => {
    await set({ unavailable: "Speech recognition doesn't run on this server: this build has no speech recognition" });
    await open();
    await dialog.getByText("doesn't run on this server").waitFor({ timeout: 3000 });
    await shot("transcript-unavailable");
    await esc();
    await set({ unavailable: null });
  });
  await step("transcript: a video in a media bin", async () => {
    const bin = page.getByTestId("bottom-bin");
    await bin.getByRole("tab", { name: "Media", exact: true }).click();
    await page.getByText("Motion Loops", { exact: true }).first().click();
    await settle(500);
    const tile = (name) => bin.locator(".cell", { hasText: name });
    const transcript = async (name) => {
      await tile(name).click({ button: "right" });
      await page.getByRole("menuitem", { name: "Transcript…" }).click();
      await dialog.waitFor({ timeout: 3000 });
      await settle(300);
    };
    await tile("Particles Rising").click({ button: "right", timeout: 3000 });
    await settle(200);
    await shot("transcript-video-menu");
    await esc();
    await transcript("Particles Rising");
    await page.getByLabel("Listen to").selectOption("Track 2: Spanish");
    await shot("transcript-video-tracks");
    await page.getByTestId("transcript-make").click();
    await dialog.getByText("welcome").waitFor({ timeout: 8000 });
    await dialog.getByText("They did not make a plan").click();
    await dialog.locator(".line.here").getByText("They did not make a plan").waitFor({ timeout: 3000 });
    await dialog.getByRole("button", { name: "Pause" }).click({ timeout: 3000 });
    await shot("transcript-video-read");
    await esc();
    await transcript("Light Leaks");
    await dialog.getByText("This video has no sound").waitFor({ timeout: 3000 });
    if (await page.getByTestId("transcript-make").count()) throw new Error("Make is offered for a video without sound");
    await shot("transcript-video-no-sound");
    await esc();
  });
}
