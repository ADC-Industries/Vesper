// The Library's Import button (owner 2026-12-19): one button in the Library's head that opens the
// Oriel menu's Import items, drawn as the Oriel menu's pane, from one source (`importItems`).

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { MenuItem } from "./menu";
import { LIBRARY_READ_ONLY, importItems, orielMenu, type ImportMenuContext, type OrielMenuContext } from "./orielMenu";
import { importMenuContext } from "./importMenu.svelte";
import { IMPORT_VIEWS, importsHere } from "../pages/library/logic";

function ctx(over: Partial<OrielMenuContext> = {}): OrielMenuContext {
  const calls: string[] = [];
  const act = new Proxy({}, { get: (_t, k) => (...a: unknown[]) => calls.push(`${String(k)}:${JSON.stringify(a)}`) }) as OrielMenuContext["act"];
  return {
    appName: "Oriel",
    desktop: true,
    route: "library",
    available: () => true,
    undoLabel: null,
    redoLabel: null,
    undoBusy: false,
    audienceOn: false,
    stageOn: false,
    continuous: false,
    slideView: "grid",
    mediaVisible: true,
    edit: { can: () => false, run: vi.fn() },
    updates: false,
    act,
    ...over,
    // (Read back by the test.)
    ...({ calls } as object),
  } as OrielMenuContext;
}

/** What a row shows and does, comparable. */
function rows(items: MenuItem[], c: OrielMenuContext): unknown[] {
  const calls = (c as unknown as { calls: string[] }).calls;
  return items.map((i) => {
    if (i.type !== "item") return i;
    calls.length = 0;
    i.run?.();
    const { run: _run, ...shown } = i;
    return { ...shown, runs: [...calls] };
  });
}

const read = (rel: string) => readFileSync(join(__dirname, rel), "utf8");

describe("the Library's Import menu", () => {
  it("has exactly the Oriel menu's Import items: labels, shortcuts, reasons and actions", () => {
    const cases: Partial<OrielMenuContext>[] = [
      {},
      { desktop: false },
      { available: (r) => r !== "library" },
      { packageRefusal: { backup: null, import: "Only the site's admins may import Codex export files." } },
      { packageRefusal: { backup: null, import: "Viewers can't import." } },
      { libraryReadOnly: true },
      { libraryReadOnly: true, packageRefusal: { backup: null, import: "Viewers can't import." } },
      { libraryReadOnly: true, available: (r) => r !== "library" },
    ];
    for (const over of cases) {
      const c = ctx(over);
      const pane = orielMenu(c).find((m) => m.id === "import")!;
      const lib = importItems(c as ImportMenuContext);
      expect(rows(lib, c)).toEqual(rows(pane.items, c));
      expect(lib.length).toBeGreaterThan(5);
    }
    // Read-only (a viewer): the rows stay, disabled with the reason.
    const viewer = importItems(ctx({ packageRefusal: { backup: null, import: "Viewers can't import." } }) as ImportMenuContext);
    const codex = viewer.find((i) => i.type === "item" && i.id === "codex-import");
    expect(codex).toMatchObject({ disabled: true, title: "Viewers can't import.", note: "not for viewers" });
    // Media Files… is the menu's media import (it goes to the media view first).
    const c = ctx();
    const media = importItems(c as ImportMenuContext).find((i) => i.type === "item" && i.id === "media-files");
    expect(rows([media!], c)).toMatchObject([{ label: "Media Files…", runs: ["importMedia:[]"] }]);
  });

  it("while the Library is read only, the rows that write into it can't be clicked, in both menus", () => {
    const writing = ["lyrics", "chordpro", "media-files", "songselect", "pptx"];
    for (const refusal of [null, "Viewers can't import."]) {
      const c = ctx({ libraryReadOnly: true, packageRefusal: { backup: null, import: refusal } });
      for (const list of [importItems(c as ImportMenuContext), orielMenu(c).find((m) => m.id === "import")!.items]) {
        const byId = new Map(list.flatMap((i) => (i.type === "item" ? [[i.id, i] as const] : [])));
        for (const id of writing) expect(byId.get(id), id).toMatchObject({ disabled: true, title: LIBRARY_READ_ONLY });
        // The package rows keep their own reasons (or none).
        for (const id of ["codex-import", "propresenter"]) {
          if (refusal) expect(byId.get(id), id).toMatchObject({ disabled: true, title: refusal });
          else expect(byId.get(id)?.disabled, id).toBeFalsy();
        }
      }
    }
    // Not read only: they can.
    const ok = importItems(ctx() as ImportMenuContext);
    for (const id of writing) expect((ok.find((i) => i.type === "item" && i.id === id) as { disabled?: boolean }).disabled, id).toBeFalsy();
    // A server with no Codex library: Media Files… says that, not the read-only reason.
    const noLib = importItems(ctx({ libraryReadOnly: true, available: (r) => r !== "library" }) as ImportMenuContext);
    expect(noLib.find((i) => i.type === "item" && i.id === "media-files")).toMatchObject({ disabled: true, title: "This server has no Codex library (update the server)" });
    // The shared state: read only when not connected (the Library's connection card).
    expect(importMenuContext(false).libraryReadOnly).toBe(true);
    expect(importMenuContext(true).libraryReadOnly).toBe(false);
  });

  it("both menus take their items and actions from the one source", () => {
    const panel = read("../pages/library/ItemsPanel.svelte");
    const oriel = read("./OrielMenu.svelte");
    expect(panel).toMatch(/importItems\(importMenuContext\(\$connStatus\.phase === "online"\)\)/);
    expect(oriel).toContain("importMenuContext(online)");
    expect(oriel).toContain("...imp.act");
    expect(read("./orielMenu.ts")).toMatch(/id: "import",\s*label: "Import",\s*items: importItems\(c\)/);
    // The pane is one component: the Oriel menu and the button draw it, no copied styles.
    expect(oriel).toContain("<MenuPane");
    expect(read("./MenuButton.svelte")).toContain("<MenuPane");
    expect(oriel).not.toContain(".it.hot");
  });

  it("is the only import control in the head, in the views where something can be imported", () => {
    const panel = read("../pages/library/ItemsPanel.svelte");
    const head = panel.slice(panel.indexOf('<div class="head">'), panel.indexOf("</div>", panel.indexOf('<div class="head">')));
    expect(head.match(/<MenuButton\b/g)).toHaveLength(1);
    expect(head).toMatch(/\{#if !editing && importsHere\(view\.kind\)\}\s*(<!--[^]*?-->\s*)?<MenuButton label="Import"/);
    // No other import buttons left there.
    const otherImports = [...head.matchAll(/<Button\b[^>]*>([^<]*)<\/Button>/g)].map((m) => m[0]).filter((b) => /import/i.test(b));
    expect(otherImports).toEqual([]);
    expect(head).not.toContain("import-chordpro");
    expect(head).not.toContain("import-songselect");

    expect([...IMPORT_VIEWS]).toEqual(["songs", "media", "collections"]);
    for (const k of ["songs", "media", "collections"]) expect(importsHere(k), k).toBe(true);
    for (const k of ["bin", "mediaPlaylist", "groups", "themes", "props", "trash"]) expect(importsHere(k), k).toBe(false);
  });
});
