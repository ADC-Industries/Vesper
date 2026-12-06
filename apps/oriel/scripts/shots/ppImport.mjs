// Shots of Import ▸ ProPresenter Library… (desktop app; see scripts/shots.mjs for `ctx`): a
// second tab of the same browser context with a stand-in for the desktop shell
// (`__TAURI_INTERNALS__`): the ProPresenter folder found, a made-up library read (its
// sections), the package "sent" (the stub's routes/packages.mjs previews it as a re-import).
// The folder, the Codex cards, the item picker (this collection took an import before: the
// configuration unticked; the Looks and Audio inputs ticked by hand), the Vesper for the looks
// (one audio input's ProPresenter device is one of the stub's by name, two aren't), its screens
// matched, audience and stage screens (test/stub/routes/lookImport.mjs compares them), the
// looks' conflicts, the package's
// conflicts (changed on both sides) with the documents deleted here, and the report (the line
// for the audio inputs that need a sound device). Made-up
// names only. Nothing is read from a real library.

const song = (n, name, lib) => ({ kind: "presentation", id: `5e5e5e5e-1111-4222-8333-9444555666${String(n).padStart(2, "0")}`, name, group: lib });
const item = (kind, n, name, group) => ({ kind, id: `6e6e6e6e-1111-4222-8333-9444555666${String(n).padStart(2, "0")}`, name, ...(group ? { group } : {}) });
const LIB_A = "7e7e7e7e-1111-4222-8333-944455566601";
const LIB_B = "7e7e7e7e-1111-4222-8333-944455566602";

const SCAN = {
  scan: "made-up-scan",
  folder: "C:\\Users\\Operator\\Documents\\ProPresenter",
  name: "Made-up Church",
  identity: "11111111-2222-5333-8444-555555555555",
  sections: [
    {
      key: "libraries",
      label: "Libraries",
      config: false,
      items: [
        { kind: "library", id: LIB_A, name: "Sunday Songs" },
        song(1, "Paper Lanterns", LIB_A),
        song(2, "Quiet Harbour", LIB_A),
        song(3, "Morning Has Come", LIB_A),
        song(4, "Rivers of Grace", LIB_A),
        song(5, "Evening Hymn", LIB_A),
        song(6, "Lanterns", LIB_A),
        song(7, "Harvest Song", LIB_A),
        song(9, "Brand New Song", LIB_A),
        { kind: "library", id: LIB_B, name: "Readings" },
        song(10, "Morning Psalm", LIB_B),
        song(11, "Evening Prayer", LIB_B),
      ],
    },
    { key: "playlists", label: "Playlists", config: false, items: [item("playlistNode", 1, "Week 1", "Sundays"), item("playlistNode", 2, "Week 2", "Sundays"), item("playlistNode", 3, "Christmas Eve", "Specials")] },
    { key: "themes", label: "Themes", config: false, items: [item("theme", 4, "Lower Thirds"), item("theme", 5, "Plain Lyrics")] },
    { key: "mediaBins", label: "Media bins", config: false, items: [item("mediaBin", 6, "Backgrounds"), item("mediaBin", 7, "Countdowns")] },
    { key: "audioPlaylists", label: "Audio playlists", config: false, items: [item("playlistNode", 8, "Walk-in Music")] },
    { key: "groups", label: "Groups", config: true, items: [item("globalGroup", 9, "Verse"), item("globalGroup", 10, "Chorus"), item("globalGroup", 11, "Bridge")] },
    { key: "timers", label: "Timers", config: true, items: [item("timer", 12, "Service Countdown")] },
    { key: "stageLayouts", label: "Stage layouts", config: true, items: [item("stageLayout", 13, "Band"), item("stageLayout", 14, "Speaker")] },
    { key: "messages", label: "Messages", config: true, items: [item("message", 15, "Parking Lot")] },
    { key: "macros", label: "Macros", config: true, items: [item("macro", 16, "Walk-in"), item("macro", 17, "Service Start")] },
    { key: "clearGroups", label: "Clear groups", config: true, items: [item("clearGroup", 20, "Clear All"), item("clearGroup", 21, "Lyrics Off")] },
    { key: "looks", label: "Looks", config: true, server: true, items: [item("look", 18, "Default"), item("look", 19, "Lyrics Only"), item("look", 22, "Lower Third")] },
    { key: "masks", label: "Masks", config: true, server: true, items: [item("mask", 23, "Corner Logo")] },
    { key: "audioInputs", label: "Audio inputs", config: true, server: true, items: [item("audioInput", 31, "Band Feed"), item("audioInput", 30, "Pulpit Mic"), item("audioInput", 32, "Choir Mics")] },
    { key: "screens", label: "Screens", config: true, unavailable: "Not imported: the Looks' screens are matched to the chosen Vesper's own screens", items: [item("screen", 24, "Main Projector"), item("screen", 25, "Side Screens"), item("screen", 26, "Lower Third Feed"), item("screen", 27, "Stage Monitor"), item("screen", 28, "Pastor Confidence")] },
  ],
  screens: [
    { id: "6e6e6e6e-1111-4222-8333-944455566624", name: "Main Projector", stage: false },
    { id: "6e6e6e6e-1111-4222-8333-944455566625", name: "Side Screens", stage: false },
    { id: "6e6e6e6e-1111-4222-8333-944455566626", name: "Lower Third Feed", stage: false },
    { id: "6e6e6e6e-1111-4222-8333-944455566627", name: "Stage Monitor", stage: true },
    { id: "6e6e6e6e-1111-4222-8333-944455566628", name: "Pastor Confidence", stage: true },
  ],
  lookUses: [
    { look: "6e6e6e6e-1111-4222-8333-944455566618", screens: ["6e6e6e6e-1111-4222-8333-944455566624", "6e6e6e6e-1111-4222-8333-944455566625", "6e6e6e6e-1111-4222-8333-944455566627", "6e6e6e6e-1111-4222-8333-944455566628"], masks: [] },
    { look: "6e6e6e6e-1111-4222-8333-944455566619", screens: ["6e6e6e6e-1111-4222-8333-944455566624", "6e6e6e6e-1111-4222-8333-944455566627", "6e6e6e6e-1111-4222-8333-944455566628"], masks: [] },
    { look: "6e6e6e6e-1111-4222-8333-944455566622", screens: ["6e6e6e6e-1111-4222-8333-944455566626"], masks: ["6e6e6e6e-1111-4222-8333-944455566623"] },
  ],
  report: {
    counts: {},
    missingMedia: [],
    unsupportedActions: { "action.communication": 2 },
    unmappedFeatures: { "slide.buildIn": 14, "cue.hotKey": 6 },
    fonts: [{ family: "Made-up Display", uses: 40, availability: "proprietary", substitute: "Noto Sans" }],
    parseFailures: [{ file: "Libraries/Sunday Songs/Damaged.pro", error: "not a ProPresenter document" }],
  },
};

const SERVER_DOCS = {
  looks: [
    {
      schemaVersion: 2,
      id: "6e6e6e6e-1111-4222-8333-944455566618",
      name: "Default",
      stageScreens: [{ screen: "6703b24e-2f82-47a2-9986-b8043c7fb592", layout: { id: "6e6e6e6e-1111-4222-8333-944455566613", name: "Band" } }],
    },
    { schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566619", name: "Lyrics Only" },
    { schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566622", name: "Lower Third" },
  ],
  masks: [{ schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566623", name: "Corner Logo", slide: { id: "6e6e6e6e-1111-4222-8333-944455566699" } }],
  audioInputs: [
    { schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566630", name: "Pulpit Mic", mode: "on", audio: { volumeDb: -3 } },
    { schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566631", name: "Band Feed", audio: { channels: [{ source: 2, dest: 0 }, { source: 3, dest: 1 }] } },
    { schemaVersion: 2, id: "6e6e6e6e-1111-4222-8333-944455566632", name: "Choir Mics" },
  ],
  // The ProPresenter computer's devices: the stub has "USB Audio Interface" (its description).
  audioInputDevices: [
    { schemaVersion: 1, input: "6e6e6e6e-1111-4222-8333-944455566630", source: { type: "device", name: "USB Audio Interface" } },
    { schemaVersion: 1, input: "6e6e6e6e-1111-4222-8333-944455566631", source: { type: "device", name: "Made-up Stage Box" } },
  ],
  uses: 2,
};

const SENT = {
  preview: { id: "5e5e5e5e-1111-4222-8333-944455566677", manifest: { format: "vesper-package", version: 1, kind: "collection", createdAt: "2026-12-01T20:00:00Z", source: { id: "7c1d2e3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f", name: "Made-up Church" }, documents: [], media: [] }, mediaBytes: 0, items: [] },
  omitted: 2,
  missing: [{ name: "Countdown loop", reason: "not found on this computer" }],
};

export default async function ({ page, stub, step, shotOf }) {
  const tab = await page.context().newPage();
  await tab.addInitScript(
    ({ scan, sent, serverDocs }) => {
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
        transformCallback: () => 0,
        invoke: async (cmd) => {
          if (cmd === "discover_servers") return [];
          if (cmd === "launch_link") return null;
          if (cmd === "launcher_oriel_key") return null;
          if (cmd === "plugin:event|listen") return 1;
          if (cmd === "downloads_list") return [];
          if (cmd === "pp_default_folder") return scan.folder;
          if (cmd === "pp_scan") return scan;
          if (cmd === "pp_send") return sent;
          if (cmd === "pp_server_documents") return serverDocs;
          if (cmd === "pp_cancel") return null;
          throw new Error(`${cmd}: not in the shots`);
        },
      };
    },
    { scan: SCAN, sent: SENT, serverDocs: SERVER_DOCS },
  );
  const settle = async (ms) => {
    await tab.waitForLoadState("networkidle").catch(() => {});
    await new Promise((r) => setTimeout(r, ms));
  };
  const dialog = () => tab.locator(".ui-dialog");
  try {
    await tab.goto(stub.url + "/");
    await tab.locator("#addr").fill(stub.url);
    await tab.getByRole("button", { name: "Connect", exact: true }).click();
    await tab.locator(".oriel .logo").waitFor({ timeout: 15_000 });
    await settle(600);
    await step("propresenter import: the folder", async () => {
      await tab.locator(".oriel .logo").click();
      await settle(150);
      await tab.locator(`[data-cat="3"]`).hover();
      await settle(150);
      await tab.getByRole("menu").getByRole("menuitem", { name: "ProPresenter Library…", exact: true }).click();
      await dialog().waitFor({ timeout: 5000 });
      await settle(300);
      await shotOf(tab, "pp-import-folder");
    });
    await step("propresenter import: the Codex", async () => {
      await dialog().getByRole("button", { name: "Read Library", exact: true }).click();
      await tab.getByTestId("pp-targets").waitFor({ timeout: 5000 });
      await settle(1800);
      await shotOf(tab, "pp-import-codex");
    });
    await step("propresenter import: the collection", async () => {
      await tab.getByTestId("pp-targets").locator("button.card").first().click();
      await tab.getByTestId("pp-collections").waitFor({ timeout: 5000 });
      await settle(300);
      await shotOf(tab, "pp-import-collection");
    });
    await step("propresenter import: the items", async () => {
      await tab.getByTestId("pp-collections").locator("input[type=radio]").first().check();
      await dialog().getByRole("button", { name: "Next", exact: true }).click();
      await tab.getByTestId("pp-items").waitFor({ timeout: 5000 });
      await dialog().getByRole("button", { name: "Expand Groups" }).click();
      await settle(300);
      await shotOf(tab, "pp-import-items");
      await dialog().getByRole("textbox", { name: "Search the items" }).fill("morning");
      await settle(300);
      await shotOf(tab, "pp-import-items-search");
      await dialog().getByRole("textbox", { name: "Search the items" }).fill("");
    });
    await step("propresenter import: the looks' Vesper and screens", async () => {
      // (The configuration isn't ticked after an earlier import: the looks are ticked by hand.)
      await dialog().getByRole("button", { name: "Expand Looks" }).click();
      await dialog()
        .locator("section.sec")
        .filter({ has: tab.locator("span.label", { hasText: /^Looks$/ }) })
        .locator("header input[type=checkbox]")
        .check();
      await dialog()
        .locator("section.sec")
        .filter({ has: tab.locator("span.label", { hasText: /^Audio inputs$/ }) })
        .locator("header input[type=checkbox]")
        .check();
      await settle(200);
      await dialog().locator(".sections").evaluate((el) => (el.scrollTop = el.scrollHeight));
      await settle(300);
      await shotOf(tab, "pp-import-items-looks");
      await dialog().getByRole("button", { name: "Next", exact: true }).click();
      await tab.getByTestId("pp-servers").waitFor({ timeout: 5000 });
      await settle(300);
      await shotOf(tab, "pp-import-server");
      await tab.getByTestId("pp-servers").locator("button.card").first().click();
      await tab.getByTestId("pp-screens").waitFor({ timeout: 5000 });
      await settle(300);
      await shotOf(tab, "pp-import-screens");
      await dialog().getByRole("combobox", { name: "Screen for Lower Third Feed" }).selectOption({ label: "Main Projector" });
      await settle(300);
      await shotOf(tab, "pp-import-screens-twice");
      await dialog().getByRole("combobox", { name: "Screen for Lower Third Feed" }).selectOption({ label: "Not used" });
    });
    await step("propresenter import: the looks' conflicts", async () => {
      await dialog().getByRole("button", { name: "Next", exact: true }).click();
      await tab.getByTestId("pp-look-collisions").waitFor({ timeout: 8000 });
      const found = await tab.getByTestId("pp-input-devices").textContent();
      if (!/1 with its sound device on .*, 2 without/.test(found ?? "")) throw new Error(`the audio inputs' devices aren't told: ${found}`);
      await settle(300);
      await shotOf(tab, "pp-import-look-conflicts");
      await dialog().getByRole("button", { name: "Keep both", exact: true }).click();
      await settle(200);
    });
    await step("propresenter import: conflicts", async () => {
      await dialog().getByRole("button", { name: "Import", exact: true }).click();
      await tab.getByTestId("pp-collisions").waitFor({ timeout: 8000 });
      await settle(300);
      await shotOf(tab, "pp-import-conflict");
      await dialog().getByRole("button", { name: "Skip all", exact: true }).click();
      await dialog().getByTestId("collision-deleted").getByRole("checkbox").first().check();
      await settle(300);
      await shotOf(tab, "pp-import-answered");
    });
    await step("propresenter import: the report", async () => {
      await dialog().getByRole("button", { name: "Import", exact: true }).click();
      await tab.getByTestId("pp-report").waitFor({ timeout: 8000 });
      const line = await tab.getByTestId("pp-no-device").textContent();
      if (!line?.includes("2 audio inputs need a sound device: Settings ▸ Audio")) throw new Error(`no line for the audio inputs without a device: ${line}`);
      await dialog().locator("details").first().evaluate((d) => (d.open = true));
      await settle(300);
      await shotOf(tab, "pp-import-report");
    });
  } finally {
    await tab.close();
  }
}
