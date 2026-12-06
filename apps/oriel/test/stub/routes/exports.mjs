// Exports and printouts' stub routes (see server.mjs's header for the interface):
// - `GET /presentations/{id}/export?format=&w=`: a tiny made-up PDF or zip with its file name;
// - `GET /playlists/{id}/order-of-service` (JSON) from the fixtures' playlist and presentations
//   (words from their text elements; a made-up copyright line for the songs; the made-up
//   licence number), and `….pdf` as a tiny made-up PDF.

const PDF = "%PDF-1.7\n% stub\n%%EOF\n";

function slideText(slide) {
  const out = [];
  for (const e of slide.elements ?? []) {
    const t = e.kind?.type === "text" ? e.kind.text : null;
    if (!t) continue;
    for (const p of t.paragraphs ?? []) out.push((p.runs ?? []).map((r) => r.text ?? "").join(""));
  }
  return out.join("\n").trim();
}

export default function exportsRoutes(ctx) {
  const { fx, json, apiError } = ctx;

  const file = (res, type, name, body) => {
    res.writeHead(200, {
      "Content-Type": type,
      "Content-Disposition": `attachment; filename="${name}"; filename*=UTF-8''${encodeURIComponent(name)}`,
      "Access-Control-Allow-Origin": "*",
      "Access-Control-Expose-Headers": "Content-Disposition",
    });
    res.end(body);
  };

  const order = (id, query) => {
    const pl = fx.get(`playlists__${id}`);
    if (!pl) return null;
    const on = (k) => query.get(k) === "true";
    const items = pl.items
      .filter((i) => i.enabled !== false)
      .map((i) => {
        const kind = { header: "header", presentation: "presentation", media: "media", videoInput: "videoInput", placeholder: "placeholder" }[i.kind.type] ?? "other";
        const item = { kind, title: i.displayName };
        const p = kind === "presentation" ? fx.get(`presentations__${i.kind.presentation?.id ?? i.presentation?.id}`) : null;
        if (p && on("ccli") && kind === "presentation" && i.displayName !== "Welcome") {
          item.ccli = `${i.displayName}\nA. Writer\nCCLI Song # 70000${(i.displayName.length % 9) + 1}`;
        }
        if (p && on("lyrics")) {
          item.lyrics = (p.sections ?? [])
            .map((s) => ({ name: s.name ?? "", text: (s.slides ?? []).filter((x) => x.enabled !== false).map(slideText).filter(Boolean).join("\n\n") }))
            .filter((s) => s.text);
        }
        if (p && on("notes") && i.displayName === "Welcome") item.notes = "Lights down after the countdown";
        return item;
      });
    return { playlist: id, title: pl.name, items, ...(on("ccli") ? { license: "CCLI Licence # 1234567" } : {}) };
  };

  return function handle(req, res, { parts, query }) {
    if (req.method !== "GET") return false;
    if (parts[0] === "presentations" && parts[2] === "export" && parts.length === 3) {
      const p = fx.get(`presentations__${parts[1]}`);
      if (!p) return apiError(res, 404, "notFound", "presentation not found"), true;
      const format = query.get("format") ?? "pdf";
      if (format === "pdf") file(res, "application/pdf", `${p.name}.pdf`, PDF);
      else file(res, "application/zip", `${p.name} (${format === "png" ? "PNG" : "JPEG"}).zip`, "PK\u0005\u0006" + "\u0000".repeat(18));
      return true;
    }
    if (parts[0] === "playlists" && parts.length === 3 && parts[2].startsWith("order-of-service")) {
      const o = order(parts[1], query);
      if (!o) return apiError(res, 404, "notFound", "playlist not found"), true;
      if (parts[2] === "order-of-service.pdf") file(res, "application/pdf", `${o.title} - Order of Service.pdf`, PDF);
      else json(res, 200, o);
      return true;
    }
    return false;
  };
}
