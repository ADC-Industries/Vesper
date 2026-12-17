// An imported presentation's original file (crates/protocol/README.md, "The original file"),
// for the originals shots only (`originalsStub.on`; every other shot shows no such row): Booth
// A's captured "Welcome" answers as a made-up PowerPoint import that keeps "Welcome slides.pptx"
// (its document gains `originalFile`), `GET /presentations/{id}/original` says where it stands
// (`originalsStub.state`), the Codex route downloads a few made-up bytes, and `DELETE` removes
// it (then the document has none). All names are made up.

/** Switched on by the originals shots. */
export const originalsStub = { on: false, state: "local", removed: false };

const WELCOME = "9183fec1-f33a-415d-b452-dcd2f557ece6";
const BOOTH_A = "6c931ace-df87-4f16-960c-43669b655534";
const FILE = { item: "0a1b2c3d4e5f6a7b", name: "Welcome slides.pptx", size: 4_718_592, sha256: "ab".repeat(32) };

export default function originalsRoutes({ fx, json, apiError }) {
  return (req, res, { path, parts }) => {
    if (!originalsStub.on || parts[0] === undefined) return false;
    const kept = !originalsStub.removed;
    if (req.method === "GET" && path === `/presentations/${WELCOME}`) {
      const doc = fx.get(`presentations__${WELCOME}`);
      if (!doc) return false;
      json(res, 200, kept ? { ...doc, originalFile: FILE } : doc);
      return true;
    }
    if (req.method === "GET" && path === `/presentations/${WELCOME}/original`) {
      if (!kept) apiError(res, 404, "notFound", "this presentation keeps no original file");
      else json(res, 200, { collection: BOOTH_A, presentation: WELCOME, file: FILE, state: originalsStub.state });
      return true;
    }
    if (parts[0] === "codex" && parts[1] === "collections" && parts[3] === "presentations" && parts[4] === WELCOME && parts[5] === "original") {
      if (!kept) {
        apiError(res, 404, "notFound", "this presentation keeps no original file");
      } else if (req.method === "GET") {
        res.writeHead(200, { "Content-Type": "application/octet-stream", "Content-Disposition": `attachment; filename="${FILE.name}"` });
        res.end("made-up bytes");
      } else if (req.method === "DELETE") {
        originalsStub.removed = true;
        json(res, 200, { presentation: WELCOME, deleted: true });
      } else return false;
      return true;
    }
    return false;
  };
}
