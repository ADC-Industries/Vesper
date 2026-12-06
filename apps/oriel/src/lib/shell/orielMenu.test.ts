import { describe, expect, it, vi } from "vitest";
import type { MenuItem } from "./menu";
import { LATER, orielMenu, type OrielMenuContext } from "./orielMenu";

function ctx(over: Partial<OrielMenuContext> = {}): OrielMenuContext {
  const act = new Proxy({}, { get: (_t, k) => (k === "app" ? vi.fn() : vi.fn()) }) as OrielMenuContext["act"];
  return {
    appName: "Oriel",
    desktop: true,
    route: "show",
    available: () => true,
    undoLabel: null,
    redoLabel: null,
    undoBusy: false,
    audienceOn: true,
    stageOn: false,
    continuous: false,
    slideView: "grid",
    mediaVisible: true,
    edit: { can: () => false, run: vi.fn() },
    updates: false,
    act,
    ...over,
  };
}
const items = (m: ReturnType<typeof orielMenu>) => m.flatMap((d) => d.items).filter((i): i is Extract<MenuItem, { type: "item" }> => i.type === "item");

describe("Oriel menu", () => {
  it("has the canvas's seven panes, and Reports (batch 16)", () => {
    expect(orielMenu(ctx()).map((m) => m.label)).toEqual(["File", "Edit", "View", "Import", "Export", "Settings", "Reports", "Help"]);
    const reports = items([orielMenu(ctx())[6]!]);
    expect(reports.map((i) => i.label)).toEqual(["CCLI Usage…"]);
    expect(reports[0]!.run).toBeTruthy();
  });

  it("has no Open, Save or Save As (but Open from…), and every item runs something or says it comes later", () => {
    const all = items(orielMenu(ctx({ undoLabel: "Rename", redoLabel: "Rename" })));
    // (File ▸ Open from… copies items from another Codex: the owner's name for it, 2026-12-05.)
    expect(all.some((i) => /^(Open|Save)(?! from…$)/.test(i.label))).toBe(false);
    for (const i of all) {
      if (i.disabled) expect(i.note === LATER || !!i.title).toBe(true);
      else expect(i.run ?? i.submenu).toBeTruthy();
    }
  });

  it("keeps Lyrics from Text, and wires the Codex export file, backup and playlist packages", () => {
    const packages = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "packages" ? packages : vi.fn()) }) as OrielMenuContext["act"];
    const m = orielMenu({ ...ctx(), act });
    const imp = items([m[3]!]);
    expect(imp.find((i) => i.id === "lyrics")?.disabled).toBeFalsy();
    const all = items(m);
    for (const [id, what] of [
      ["codex-import", "import"],
      ["codex-backup", "collection"],
      ["package", "playlist"],
      ["package-out", "playlist"],
    ] as const) {
      const i = all.find((x) => x.id === id)!;
      expect(i.disabled, id).toBeFalsy();
      i.run?.();
      expect(packages).toHaveBeenLastCalledWith(what);
    }
  });

  it("offers File ▸ Send to… right after Package Playlist…", () => {
    const sendTo = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "sendTo" ? sendTo : vi.fn()) }) as OrielMenuContext["act"];
    const file = items([orielMenu({ ...ctx(), act })[0]!]);
    const at = file.findIndex((i) => i.id === "package");
    expect(file[at + 1]!.id).toBe("send-to");
    expect(file[at + 1]!.label).toBe("Send to…");
    file[at + 1]!.run?.();
    expect(sendTo).toHaveBeenCalledOnce();
  });

  it("disables Back Up Codex… and Codex Export File… with the reason when the user's role isn't allowed", () => {
    const why = "Only the site's admins may back up the Codex (Settings ▸ Backup & import)";
    const all = items(orielMenu({ ...ctx(), packageRefusal: { backup: why, import: "A site viewer may not import Codex export files" } }));
    const backup = all.find((x) => x.id === "codex-backup")!;
    expect(backup.disabled).toBe(true);
    expect(backup.title).toBe(why);
    expect(backup.note).toBe("admins only");
    const imp = all.find((x) => x.id === "codex-import")!;
    expect(imp.disabled).toBe(true);
    expect(imp.note).toBe("not for viewers");
    // A playlist's package stays anyone's; the setting is under Settings.
    expect(all.find((x) => x.id === "package-out")!.disabled).toBeFalsy();
    const settings = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "settings" ? settings : vi.fn()) }) as OrielMenuContext["act"];
    items(orielMenu({ ...ctx(), act }))
      .find((x) => x.id === "s-packages")!
      .run?.();
    expect(settings).toHaveBeenLastCalledWith("Packages");
  });

  it("imports PowerPoint, Keynote and Google Slides decks", () => {
    const importSlides = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "importSlides" ? importSlides : vi.fn()) }) as OrielMenuContext["act"];
    const pptx = items([orielMenu({ ...ctx(), act })[3]!]).find((i) => i.id === "pptx");
    expect(pptx?.label).toBe("PowerPoint / Keynote / Google Slides…");
    expect(pptx?.disabled).toBeFalsy();
    pptx?.run?.();
    expect(importSlides).toHaveBeenCalledOnce();
  });

  it("lists only Settings sections Oriel has, and nothing that opens an empty pane", () => {
    const settings = items([orielMenu(ctx())[5]!]);
    expect(settings.map((i) => i.label)).toEqual([
      "General…",
      "Screens & Looks…",
      "Audio…",
      "Captions…",
      "Keyboard Shortcuts…",
      "Network & IDN…",
      "Recording & Streaming…",
      "Media Preparation…",
      "Slide Labels…",
      "Licenses (CCLI)…",
      "Backup & Import…",
      "Check for Updates…",
    ]);
    for (const i of settings) if (!i.disabled) expect(i.run).toBeTruthy();
    expect(settings.find((i) => i.id === "s-labels")?.note).toBe(LATER);
    expect(settings.find((i) => i.id === "s-ccli")?.note).toBeUndefined();
  });

  it("checks the current page and disables pages the server can't show", () => {
    const all = items(orielMenu(ctx({ route: "timers", available: (r) => r !== "site" })));
    expect(all.find((i) => i.id === "p-timers")?.checked).toBe(true);
    expect(all.find((i) => i.id === "v-show")?.checked).toBe(false);
    const site = all.find((i) => i.id === "p-site")!;
    expect(site.disabled).toBe(true);
    expect(site.title).toMatch(/site/);
  });

  it("shows accelerators from the table, without desktop-only keys in a browser", () => {
    const desk = items(orielMenu(ctx()));
    const web = items(orielMenu(ctx({ desktop: false })));
    expect(desk.find((i) => i.id === "p-stage")).toBeUndefined();
    expect(desk.find((i) => i.id === "p-timers")?.shortcut).toBe("Ctrl+Alt+T");
    expect(desk.find((i) => i.id === "new-pres")?.shortcut).toBe("Ctrl+N");
    expect(web.find((i) => i.id === "new-pres")?.shortcut).toBeUndefined();
    expect(web.find((i) => i.id === "p-screens")?.shortcut).toBe("Ctrl+Alt+S");
    expect(web.find((i) => i.id === "v-edit")?.shortcut).toBe("Ctrl+E");
  });

  it("runs app actions through the context", () => {
    const c = ctx();
    const app = vi.fn();
    c.act = { ...c.act, app };
    items(orielMenu(c)).find((i) => i.id === "p-library")!.run!();
    expect(app).toHaveBeenCalledWith("pageLibrary");
  });

  it("runs Cut … Select All on the focused view, enabled as it says, with their keys", () => {
    const run = vi.fn();
    const can = (c: string) => c === "copy" || c === "paste";
    const edit = items([orielMenu(ctx({ edit: { can, run } }))[1]!]);
    const byId = (id: string) => edit.find((i) => i.id === id)!;
    expect(["cut", "copy", "paste", "duplicate", "delete", "select-all"].map((id) => byId(id).shortcut)).toEqual(["Ctrl+X", "Ctrl+C", "Ctrl+V", "Ctrl+D", "Delete", "Ctrl+A"]);
    expect(byId("copy").disabled).toBe(false);
    expect(byId("paste").disabled).toBe(false);
    expect(byId("cut").disabled).toBe(true);
    expect(byId("cut").title).toBe("Nothing to cut here");
    expect(byId("cut").note).toBeUndefined();
    byId("copy").run?.();
    expect(run).toHaveBeenCalledWith("copy");
    byId("select-all").run?.();
    expect(run).toHaveBeenLastCalledWith("selectAll");
  });

  it("opens the media import and Site ▸ Updates where the server has them", () => {
    const importMedia = vi.fn();
    const checkUpdates = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "importMedia" ? importMedia : k === "checkUpdates" ? checkUpdates : vi.fn()) }) as OrielMenuContext["act"];
    const all = (over: Partial<OrielMenuContext>) => items(orielMenu({ ...ctx(over), act }));
    const media = all({}).find((i) => i.id === "media-files")!;
    expect(media.disabled).toBe(false);
    media.run?.();
    expect(importMedia).toHaveBeenCalledOnce();
    expect(all({ available: (r) => r !== "library" }).find((i) => i.id === "media-files")?.disabled).toBe(true);
    // Without the Launcher's update channel: disabled, saying why (not "coming later").
    const off = all({}).find((i) => i.id === "updates")!;
    expect(off.disabled).toBe(true);
    expect(off.note).toBeUndefined();
    expect(off.title).toMatch(/Launcher/);
    const on = all({ updates: true }).find((i) => i.id === "updates")!;
    expect(on.disabled).toBe(false);
    on.run?.();
    expect(checkUpdates).toHaveBeenCalledOnce();
  });

  it("offers Import ▸ ProPresenter Library… on the desktop only, refused as the Codex export file is", () => {
    const pp = vi.fn();
    const act = new Proxy({}, { get: (_t, k) => (k === "importProPresenter" ? pp : vi.fn()) }) as OrielMenuContext["act"];
    const imp = (desktop: boolean, over: Partial<OrielMenuContext> = {}) => items([orielMenu({ ...ctx({ desktop, ...over }), act })[3]!]);
    expect(imp(false).some((i) => i.id === "propresenter")).toBe(false);
    const item = imp(true).find((i) => i.id === "propresenter")!;
    expect(item.label).toBe("ProPresenter Library…");
    expect(item.disabled).toBeFalsy();
    item.run?.();
    expect(pp).toHaveBeenCalledTimes(1);
    const refused = imp(true, { packageRefusal: { backup: null, import: "A site viewer may not import Codex export files" } }).find((i) => i.id === "propresenter")!;
    expect(refused.disabled).toBe(true);
  });
});
