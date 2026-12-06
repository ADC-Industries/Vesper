// Import ▸ ProPresenter Library…'s looks on a server (`POST /looks/import`, `…/apply`): the
// stub has a look called "Default" of its own (a look of that name is `sameName`), takes the
// second look for a `conflict`, the rest `new` (audio inputs too), and answers an apply with
// made-up counts and the audio inputs sent without a device (`noDevice`; nothing is stored).

export default function lookImportRoutes({ json }) {
  const own = new Set(["default"]);
  return (req, res, { parts }) => {
    if (req.method !== "POST" || parts[0] !== "looks" || parts[1] !== "import") return false;
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      const r = body ? JSON.parse(body) : {};
      const masks = (r.masks ?? []).map((m) => ({ kind: "mask", id: m.id, name: m.name, class: "new" }));
      const looks = (r.looks ?? []).map((l, i) => {
        const name = (l.name ?? "").trim().toLowerCase();
        if (own.has(name)) return { kind: "look", id: l.id, name: l.name, class: "sameName", existing: { id: `00d00000-0000-4000-8000-00000000000${i}`, name: "Default" }, defaultChoice: "keepBoth" };
        if (i === 1) return { kind: "look", id: l.id, name: l.name, class: "conflict", defaultChoice: "keepExisting" };
        return { kind: "look", id: l.id, name: l.name, class: "new" };
      });
      const inputs = (r.audioInputs ?? []).map((a) => ({ kind: "audioInput", id: a.id, name: a.name, class: "new" }));
      const bound = new Set((r.audioInputBindings ?? []).map((b) => b.input));
      if (parts[2] === "apply") {
        return json(res, 200, {
          added: masks.length + looks.filter((l) => l.class === "new").length + inputs.length,
          replaced: 1,
          same: 0,
          kept: 0,
          keptBoth: 1,
          skipped: [],
          notes: ["Look “Lower Third”, screen “Main Projector”: the Theme row was left empty: theme “Lower Thirds” isn't in this server's collection"],
          remapped: [],
          noDevice: (r.audioInputs ?? []).filter((a) => !bound.has(a.id)).map((a) => a.name),
        });
      }
      return json(res, 200, { items: [...masks, ...looks, ...inputs] });
    });
    return true;
  };
}
