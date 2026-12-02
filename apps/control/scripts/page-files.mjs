// The files one page of the build needs (its HTML, scripts, styles, fonts and images), from
// Vite's manifest: what packaging ships for a page served on its own (the Vesper Launcher's
// window, `launcher.html`, installed next to the Launcher). One path per line, relative to the
// build folder.
//
//   node apps/control/scripts/page-files.mjs apps/control/dist launcher.html

import { readFileSync } from "node:fs";
import { dirname, join, normalize } from "node:path";

const [dist, page] = process.argv.slice(2);
if (!dist || !page) {
  console.error("usage: page-files.mjs <build folder> <page.html>");
  process.exit(2);
}
const manifest = JSON.parse(readFileSync(join(dist, ".vite/manifest.json"), "utf8"));
if (!manifest[page]) {
  console.error(`${page} isn't a page of this build`);
  process.exit(1);
}
const files = new Set([page]);
const seen = new Set();
const walk = (key) => {
  if (seen.has(key)) return;
  seen.add(key);
  const c = manifest[key];
  if (!c) return;
  if (c.file && !c.file.endsWith(".html")) files.add(c.file);
  for (const f of [...(c.css ?? []), ...(c.assets ?? [])]) files.add(f);
  for (const k of [...(c.imports ?? []), ...(c.dynamicImports ?? [])]) walk(k);
};
walk(page);
// What the styles load (fonts, images), relative to each stylesheet.
for (const f of [...files]) {
  if (!f.endsWith(".css")) continue;
  const css = readFileSync(join(dist, f), "utf8");
  for (const m of css.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/g)) {
    const u = m[1];
    if (/^(data:|https?:|#)/.test(u)) continue;
    files.add(normalize(join(dirname(f), u.split(/[?#]/)[0])).replace(/\\/g, "/"));
  }
}
for (const f of [...files].sort()) console.log(f);
