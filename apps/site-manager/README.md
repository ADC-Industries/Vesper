# Vesper Site Manager

The app of whoever looks after a Vesper site: its machines and PCs, who may do what, the Codex and
its collections, backups, updates, remote access and the first-time setup. Slides, screens and
signage are Oriel's. A Svelte 5 + TypeScript web app on the server's public API
(`crates/protocol/README.md`), wrapped in a Tauri v2 shell for the desktop.

**One set of pages, two ways in:**

- **Desktop app** (`src-tauri/`): the family's connect screen (`@vesper/ui`), keys from this PC's
  Vesper Launcher (per-app key "site-manager") or its own pairing, links.
- **Browser**: the same `dist/`, served by the server at `http://<server>:5555/admin/`. It connects
  to the server it came from; on the server machine itself it needs no pairing. The desktop-only
  parts are hidden (`isTauri()`). The server's packages copy `dist/` into their UI folder as
  `admin/` (`docs/PACKAGING.md`, "Vesper Site Manager"); a server run from the repository uses
  `apps/site-manager/dist`.

Names are in `src/lib/config.ts` and `src-tauri/tauri.conf.json`.

## Layout

- `src/shell/`: the shell. `nav.ts` has the pages (three groups; which of them a server has),
  `app.svelte.ts` the connection and what is read when, `Shell.svelte` the window,
  `BrowserConnect.svelte` a browser's pairing, `pages/` the server's own pages (Server machine,
  Outputs, Storage/GPU/network, Logs).
- `src/lib/pages/site/`: the site's pages. They take their state from Svelte's context
  (`provideSite` / `useSite`, `src/lib/site/host.ts`), never from the shell.
- `src/lib/pages/overview/`, `src/lib/pages/collections/`: the overview; the Codex's collections.
- `src/lib/displays/`: a display machine's upkeep under Devices (program, address, diagnostics).
  What its screens show is on Oriel's Screens page.
- `src/lib/site/`: the site's state (`sitePage.svelte.ts`, on `SiteAdmin` of `@vesper/client/site`,
  which Oriel shares), updates, cloud backup, remote access.

Pages have addresses: `#/overview`, `#/devices`, `#/machine`…

## Links

`vesper-site-manager://open?server=127.0.0.1:5555` opens the app at that server (the Launcher's
"Site settings"); `vesper-site-manager://devices` a page.

## Working on it

```sh
npm install                          # once, at the repository's root
npm run dev -w site-manager          # port 5176, /api proxied to VESPER_SERVER (127.0.0.1:5555)
cd apps/site-manager && npm run check && npx vitest run && npm run build
npm run shots -- <folder>            # every page against Oriel's stub server, two sizes
```

The icon is drawn in `packages/ui/src/icons`; `packaging/icons.py` makes `src-tauri/icons` from it.
