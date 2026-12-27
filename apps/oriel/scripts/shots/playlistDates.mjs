// Shots of a playlist's date and "Keep downloaded" (see scripts/shots.mjs for `ctx`; made-up
// names only): the playlist's menu, "Date and Downloads…" (chosen servers, one gone), the tree
// with a date and marks, and Settings ▸ Media's card on a show box. The dates and marks are put
// on the stub's playlists for these shots and taken off again.
const SUNDAY = "Sunday Morning";
const ctl = (url, body) => fetch(`${url}/api/v1/__stub/library`, { method: "POST", body: JSON.stringify(body) });
const CHAPEL = "c0c1c2c3-3333-4222-8333-944455566677";

export default async function ({ page, stub, settle, shot, step, esc }) {
  const put = (id, b) => fetch(`${stub.url}/api/v1/playlists/${id}`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(b) });
  const flat = (nodes) => nodes.flatMap((n) => [n, ...flat(n.children ?? [])]);
  const lists = flat(await (await fetch(`${stub.url}/api/v1/playlists`)).json()).filter((n) => n.kind === "playlist");
  const inDays = (d) => {
    const t = new Date(Date.now() + d * 86_400_000);
    return `${t.getFullYear()}-${String(t.getMonth() + 1).padStart(2, "0")}-${String(t.getDate()).padStart(2, "0")}`;
  };
  const sunday = lists.find((n) => n.name === SUNDAY);
  const others = lists.filter((n) => n.id !== sunday?.id);
  const status = async (s) => {
    await ctl(stub.url, s);
    stub.push({ type: "codexChanged", parts: ["status"] });
    await settle(600);
  };
  const toShow = () => page.getByRole("radiogroup", { name: "Mode" }).getByRole("radio", { name: "Show" }).click();
  const row = () => page.locator(".row", { hasText: SUNDAY }).first();
  try {
    await step("playlist dates", async () => {
      await put(sunday.id, {
        serviceDate: { date: inDays(3), time: "10:30" },
        keep: { on: "servers", servers: [{ id: CHAPEL, name: "Chapel Booth" }, { id: "c0c1c2c3-9999-4222-8333-944455566677", name: "Old Gym PC" }] },
      });
      if (others[0]) await put(others[0].id, { serviceDate: { date: inDays(0) } });
      if (others[1]) await put(others[1].id, { keep: { on: "everywhere" } });
      if (others[2]) await put(others[2].id, { serviceDate: { date: inDays(250) } });
      stub.push({ type: "documentChanged", kind: "playlistNode", id: sunday.id, change: "changed", revision: "sha256:dates", by: "shots" });
      await page.getByTestId("playlist-date").first().waitFor({ timeout: 5000 });
      await page.getByRole("button", { name: "Folder Seasonal" }).click();
      await settle(300);
      await shot("playlist-dates-tree");
      await row().click({ button: "right" });
      await settle(200);
      await shot("playlist-dates-menu");
      await page.getByRole("menuitem", { name: "Date and Downloads…" }).click();
      await page.getByTestId("keep-servers").getByText("Youth Room").waitFor({ timeout: 5000 });
      await settle(300);
      await shot("playlist-dates-dialog");
      // The server that is gone, removed; then saved.
      await page.getByTestId("keep-servers").getByText("Old Gym PC").click();
      await page.getByRole("button", { name: "Save", exact: true }).click();
      await page.getByTestId("playlist-settings").waitFor({ state: "detached", timeout: 5000 });
      const saved = flat(await (await fetch(`${stub.url}/api/v1/playlists`)).json()).find((n) => n.id === sunday.id);
      if (saved.keep?.servers?.length !== 1 || saved.serviceDate?.time !== "10:30") throw new Error(`saved: ${JSON.stringify(saved)}`);
    });
    await step("media kept on a show box", async () => {
      await status({ role: "showBox", codexBox: { serverId: "0f0e0d0c-1111-4222-8333-944455566677", name: "Codex Hub", addresses: ["http://127.0.0.1:5998"] } });
      await page.keyboard.press("Control+Comma");
      await settle(600);
      await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Media", exact: true }).click();
      const card = page.getByTestId("keep-media");
      await card.waitFor({ timeout: 5000 });
      await settle(200);
      await shot("settings-media-keep-all");
      const r = await fetch(`${stub.url}/api/v1/codex/keep`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ keep: "upcoming" }) });
      if (!r.ok) throw new Error(`keep: ${r.status}`);
      stub.push({ type: "codexChanged", parts: ["status"] });
      await card.getByText("For a small disk").waitFor({ timeout: 5000 });
      await settle(200);
      await shot("settings-media-keep-few");
    });
  } finally {
    await esc();
    await fetch(`${stub.url}/api/v1/codex/keep`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ keep: "all" }) });
    for (const n of lists) await put(n.id, { serviceDate: null, keep: { on: "off" } });
    await status({ role: "normal" });
    await toShow();
    stub.push({ type: "documentChanged", kind: "playlistNode", id: sunday?.id ?? "x", change: "changed", revision: "sha256:none", by: "shots" });
    await settle(300);
  }
}
