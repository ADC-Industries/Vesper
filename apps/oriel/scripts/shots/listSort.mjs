// Shots of the library lists' sort (owner 2026-12-17; see scripts/shots.mjs for `ctx`): on the
// Show page a library's presentations with the sort menu open, a playlist folder's playlists
// (a click on the folder) sorted by item count, the Media bin sorted Z to A; on the Library page
// the songs' sort menu and a bin with its filter and sort. Media (stage 6 times): the Media bin
// by Last used, the Audio bin by Date added, a Library bin by Date added and the Library's
// videos by Date changed (with the Codex storage lines under them). Every list is put back to
// Name, A to Z at the end (the choice is remembered on the PC), and the Show page back to its
// playlist. The date sorts (Last used, Date added) show the row's time under its name.

export default async function ({ page, w, h, shot, settle, step, esc, openPage }) {
  const away = async () => {
    await page.mouse.move(w - 5, h - 5);
    await settle(300);
  };
  /** Opens a list's sort menu and picks an entry (`sort-<field>` or `sort-asc` / `sort-desc`). */
  const pick = async (kind, id) => {
    await page.getByTestId(`sort-${kind}`).first().click();
    await settle(200);
    await page.locator(`[data-menu-item="sort-${id}"]`).click();
    await settle(400);
  };
  const reset = async (kind) => {
    await pick(kind, "name");
    const label = await page.getByTestId(`sort-${kind}`).first().getAttribute("aria-label");
    if (label !== "Sort: Name, A to Z") await pick(kind, "asc");
  };
  const playlists = page.getByRole("list", { name: "Playlists", exact: true });

  await step("show: a library's presentations, the sort menu", async () => {
    await page.getByRole("list", { name: "Libraries" }).getByRole("button", { name: /^Songs/ }).click();
    await settle(600);
    await page.getByTestId("sort-presentations").click();
    await settle(300);
    await shot("sort-show-library-menu");
    await page.locator('[data-menu-item="sort-desc"]').click();
    await away();
    const names = await page.getByRole("list", { name: "Presentations" }).locator(".dname").allTextContents();
    const sorted = [...names].sort((a, b) => b.localeCompare(a));
    if (names.join("|") !== sorted.join("|")) throw new Error(`not Z to A: ${names.join(", ")}`);
    await shot("sort-show-library-za");
    await pick("presentations", "lastUsed");
    await away();
    await shot("sort-show-library-lastused");
    await reset("presentations");
  });

  await step("show: a folder's playlists, sorted by items", async () => {
    await playlists.getByText("Seasonal", { exact: true }).click();
    await settle(500);
    await away();
    await shot("sort-show-folder");
    await pick("playlists", "items");
    await pick("playlists", "desc");
    await away();
    const counts = (await page.getByRole("list", { name: "Folder contents" }).locator(".n").allTextContents()).map(Number);
    if (counts.join(",") !== [...counts].sort((a, b) => b - a).join(",")) throw new Error(`not most items first: ${counts.join(", ")}`);
    await shot("sort-show-folder-items");
    await pick("playlists", "lastUsed");
    await away();
    await shot("sort-show-folder-lastused");
    await reset("playlists");
  });

  await step("show: the media bin, Z to A", async () => {
    const bin = page.getByTestId("bottom-bin");
    await bin.getByRole("tab", { name: "Media", exact: true }).click();
    await page.getByRole("list", { name: "Media bins" }).getByText("Backgrounds").click();
    await settle(600);
    await pick("binItems", "desc");
    await away();
    await shot("sort-show-bin-za");
    await pick("binItems", "kind");
    await page.getByTestId("sort-binItems").first().click();
    await settle(200);
    await shot("sort-show-bin-menu");
    await esc();
    await pick("binItems", "lastUsed");
    await away();
    await page.getByTestId("bottom-bin").getByTestId("row-time").first().waitFor({ timeout: 3000 });
    await shot("sort-show-bin-lastused");
    await reset("binItems");
  });

  await step("show: the audio bin, by date added", async () => {
    const bin = page.getByTestId("bottom-bin");
    await bin.getByRole("tab", { name: "Audio", exact: true }).click();
    await settle(300);
    await page.getByRole("list", { name: "Audio bins and audio playlists" }).getByText("Walk-in Music").click();
    await settle(600);
    await pick("audioBin", "added");
    await away();
    await shot("sort-show-audio-added");
    await reset("audioBin");
    await bin.getByRole("tab", { name: "Media", exact: true }).click();
    await settle(300);
  });

  // Back to the playlist the next page's shots start from.
  await step("show: back to the playlist", async () => {
    if (!(await playlists.getByText("Sunday Morning").isVisible().catch(() => false))) await playlists.getByText("Sundays").click();
    await playlists.getByText("Sunday Morning").click();
    await settle(600);
    await page.getByRole("list", { name: "Playlist items" }).getByText("Morning Lantern").click();
    await settle(400);
  });

  await step("library: the songs' sort menu", async () => {
    await openPage("Library");
    const where = page.getByRole("navigation", { name: "Library" });
    await where.locator(".node", { hasText: "All songs" }).first().click();
    await settle(500);
    await page.getByTestId("sort-songs").click();
    await settle(300);
    await shot("sort-library-songs-menu");
    await page.locator('[data-menu-item="sort-changed"]').click();
    await away();
    await shot("sort-library-songs-changed");
    await pick("songs", "added");
    await away();
    await shot("sort-library-songs-added");
    await reset("songs");
  });

  await step("library: a bin with its filter and sort", async () => {
    const where = page.getByRole("navigation", { name: "Library" });
    await where.locator(".node", { hasText: "Backgrounds" }).first().click();
    await settle(900);
    await pick("binItems", "length");
    await pick("binItems", "desc");
    await away();
    await shot("sort-library-bin-length");
    await page.getByRole("searchbox", { name: "Filter the bin" }).fill("o");
    await settle(400);
    await shot("sort-library-bin-filter");
    await page.getByRole("searchbox", { name: "Filter the bin" }).fill("");
    await pick("binItems", "added");
    await away();
    await shot("sort-library-bin-added");
    await reset("binItems");
  });

  await step("library: the videos by date changed, and the storage lines", async () => {
    const where = page.getByRole("navigation", { name: "Library" });
    await where.locator(".node", { hasText: "Videos" }).first().click();
    await settle(900);
    await pick("media", "changed");
    await away();
    await page.getByTestId("row-time").first().waitFor({ timeout: 3000 });
    await shot("sort-library-media-changed");
    await reset("media");
    await where.locator(".node", { hasText: "All songs" }).first().click();
    await settle(300);
  });
}
