// File ▸ Print…: a page made for paper (an order of service, or a presentation's slides), put
// in the document for the print only and handed to the OS print dialog with window.print()
// (WebView2 on Windows, WebKitGTK on Linux, any browser). Everything else on the page is hidden
// while it prints. The HTML is built here as plain strings (unit tested); every text is escaped.

import type { OrderOfService } from "$protocol";

export function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

/** Text with its line breaks kept. */
function lines(s: string): string {
  return escapeHtml(s).replace(/\n/g, "<br>");
}

/** An order of service as printable HTML: headers as headings, the other items numbered. */
export function orderHtml(o: OrderOfService): string {
  const out: string[] = [`<h1>${escapeHtml(o.title)}</h1>`];
  let n = 0;
  for (const it of o.items) {
    if (it.kind === "header") {
      out.push(`<h2>${escapeHtml(it.title)}</h2>`);
      continue;
    }
    n += 1;
    const parts = [`<div class="item"><h3><span class="n">${n}.</span> ${escapeHtml(it.title)}</h3>`];
    if (it.ccli) parts.push(`<p class="ccli">${lines(it.ccli)}</p>`);
    for (const s of it.lyrics ?? []) {
      parts.push(`<div class="section">${s.name ? `<h4>${escapeHtml(s.name)}</h4>` : ""}<p>${lines(s.text)}</p></div>`);
    }
    if (it.notes) parts.push(`<p class="notes">Notes: ${lines(it.notes)}</p>`);
    parts.push("</div>");
    out.push(parts.join(""));
  }
  if (o.license) out.push(`<p class="license">${escapeHtml(o.license)}</p>`);
  return `<article class="order">${out.join("\n")}</article>`;
}

/** How many slides a printed page holds. */
export type SlidesPerPage = 1 | 2 | 4 | 6;
export const SLIDES_PER_PAGE: SlidesPerPage[] = [1, 2, 4, 6];

/** A presentation's slide pictures as printable HTML, `perPage` to a page. */
export function slidesHtml(title: string, urls: string[], perPage: SlidesPerPage): string {
  const pages: string[] = [];
  for (let i = 0; i < urls.length; i += perPage) {
    const cells = urls
      .slice(i, i + perPage)
      .map((u, k) => `<figure><img src="${escapeHtml(u)}" alt="Slide ${i + k + 1}"><figcaption>${i + k + 1}</figcaption></figure>`)
      .join("");
    pages.push(`<section class="sheet per-${perPage}">${i === 0 ? `<h1>${escapeHtml(title)}</h1>` : ""}<div class="grid">${cells}</div></section>`);
  }
  return `<article class="slides">${pages.join("\n")}</article>`;
}

/** The print page's own styles (black on white whatever Oriel's theme). */
export const PRINT_CSS = `
#oriel-print { display: none; }
@media print {
  @page { margin: 15mm; }
  body > *:not(#oriel-print) { display: none !important; }
  html, body { background: #fff !important; height: auto !important; overflow: visible !important; }
  #oriel-print { display: block; color: #000; background: #fff; font: 11pt/1.35 system-ui, "Segoe UI", "Noto Sans", "DejaVu Sans", Arial, sans-serif; }
  #oriel-print h1 { font-size: 20pt; margin: 0 0 10pt; }
  #oriel-print .order h2 { font-size: 13pt; color: #333; margin: 16pt 0 2pt; break-after: avoid; }
  #oriel-print .order h3 { font-size: 12pt; margin: 9pt 0 2pt; break-after: avoid; }
  #oriel-print .order .n { display: inline-block; min-width: 1.6em; }
  #oriel-print .order .item > :not(h3) { margin-left: 1.6em; }
  #oriel-print .order h4 { font-size: 9pt; color: #555; margin: 6pt 0 1pt; break-after: avoid; }
  #oriel-print .order p { margin: 0 0 4pt; }
  #oriel-print .order .section p { break-inside: avoid; }
  #oriel-print .order .ccli, #oriel-print .order .license { font-size: 8.5pt; color: #555; }
  #oriel-print .order .notes { color: #444; }
  #oriel-print .order .license { margin-top: 18pt; }
  #oriel-print .slides .sheet { break-after: page; }
  #oriel-print .slides .sheet:last-child { break-after: auto; }
  #oriel-print .slides .grid { display: grid; gap: 10pt; }
  #oriel-print .slides .per-2 .grid, #oriel-print .slides .per-1 .grid { grid-template-columns: 1fr; }
  #oriel-print .slides .per-4 .grid, #oriel-print .slides .per-6 .grid { grid-template-columns: 1fr 1fr; }
  #oriel-print .slides figure { margin: 0; break-inside: avoid; }
  #oriel-print .slides img { width: 100%; display: block; border: 0.5pt solid #999; }
  #oriel-print .slides figcaption { font-size: 8pt; color: #555; text-align: right; }
}`;

/** Waits until every picture in `root` has loaded (or failed), at most `timeoutMs`. */
function pictures(root: HTMLElement, timeoutMs: number): Promise<void> {
  const waits = [...root.querySelectorAll("img")]
    .filter((i) => !i.complete)
    .map((i) => new Promise<void>((r) => {
      i.addEventListener("load", () => r(), { once: true });
      i.addEventListener("error", () => r(), { once: true });
    }));
  return Promise.race([Promise.all(waits).then(() => undefined), new Promise<void>((r) => setTimeout(r, timeoutMs))]);
}

/**
 * Prints `html` through the OS print dialog: the page goes in for the print (its pictures
 * loaded first) and comes out again afterwards.
 */
export async function printHtml(html: string, opts: { title?: string; timeoutMs?: number } = {}): Promise<void> {
  document.getElementById("oriel-print")?.remove();
  document.getElementById("oriel-print-css")?.remove();
  const style = document.createElement("style");
  style.id = "oriel-print-css";
  style.textContent = PRINT_CSS;
  const root = document.createElement("div");
  root.id = "oriel-print";
  root.innerHTML = html;
  document.head.appendChild(style);
  document.body.appendChild(root);
  const oldTitle = document.title;
  // The title is the print job's (and a saved PDF's) name.
  if (opts.title) document.title = opts.title;
  const cleanup = () => {
    root.remove();
    style.remove();
    document.title = oldTitle;
  };
  try {
    await pictures(root, opts.timeoutMs ?? 30_000);
    window.print();
  } finally {
    // window.print() returns when the dialog closes in most engines; some return at once and
    // fire afterprint later: wait for that, briefly.
    await new Promise<void>((r) => {
      const t = setTimeout(r, 1500);
      window.addEventListener("afterprint", () => (clearTimeout(t), r()), { once: true });
    });
    cleanup();
  }
}
