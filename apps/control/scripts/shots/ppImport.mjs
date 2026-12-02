// Shots of Import ▸ ProPresenter Library… (desktop app; see scripts/shots.mjs for `ctx`): a
// second tab of the same browser context with a stand-in for the desktop shell
// (`__TAURI_INTERNALS__`): the ProPresenter folder found, a made-up library read (its
// sections), the package "sent" (the stub's routes/packages.mjs previews it as a re-import).
// The folder, the Codex cards, the item picker (this collection took an import before: the
// configuration unticked), the conflicts (changed on both sides) with the documents deleted
// here, and the report. Made-up names only. Nothing is read from a real library.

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
    { key: "macros", label: "Macros", config: true, unavailable: "Not imported yet: a collection can't take these over the network", items: [item("macro", 16, "Walk-in"), item("macro", 17, "Service Start")] },
    { key: "looks", label: "Looks", config: true, unavailable: "Not imported: each Vesper sets these up for its own screens (Screens & Looks)", items: [item("look", 18, "Default"), item("look", 19, "Lyrics Only")] },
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

const SENT = {
  preview: { id: "5e5e5e5e-1111-4222-8333-944455566677", manifest: { format: "vesper-package", version: 1, kind: "collection", createdAt: "2026-12-01T20:00:00Z", source: { id: "7c1d2e3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f", name: "Made-up Church" }, documents: [], media: [] }, mediaBytes: 0, items: [] },
  omitted: 2,
  missing: [{ name: "Countdown loop", reason: "not found on this computer" }],
};

export default async function ({ page, stub, step, shotOf }) {
  const tab = await page.context().newPage();
  await tab.addInitScript(
    ({ scan, sent }) => {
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
          if (cmd === "pp_cancel") return null;
          throw new Error(`${cmd}: not in the shots`);
        },
      };
    },
    { scan: SCAN, sent: SENT },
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
      await dialog().locator("details").first().evaluate((d) => (d.open = true));
      await settle(300);
      await shotOf(tab, "pp-import-report");
    });
  } finally {
    await tab.close();
  }
}
