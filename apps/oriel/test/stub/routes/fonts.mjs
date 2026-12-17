// Fonts in the media library: `GET /fonts` lists the captured families plus a synthetic one
// from the library (`library: true`), `GET /fonts/missing` says nothing is missing unless
// `fontsStub.missing` is on (the fonts shots): then a made-up "Lobby box" lacks a made-up font
// for any presentation or playlist (the Show page's warning mark), and `GET /codex/fonts`
// lists the library's font. All names are made up.

/** Switched on by the fonts shots: every box but this one lacks a font. */
export const fontsStub = { missing: false };

const LIBRARY_FAMILY = {
  family: "Made-up Display",
  faces: [{ weight: 400, italic: false, postscriptName: "MadeUpDisplay-Regular" }],
  library: true,
};

export default function fontsRoutes({ fx, json }) {
  return (req, res, { path }) => {
    if (req.method !== "GET") return false;
    if (path === "/fonts") {
      const f = fx.get("fonts");
      const families = [...f.families, LIBRARY_FAMILY].sort((a, b) => a.family.toLowerCase().localeCompare(b.family.toLowerCase()));
      json(res, 200, { ...f, families });
      return true;
    }
    if (path === "/fonts/missing") {
      json(res, 200, { boxes: fontsStub.missing ? [{ name: "Lobby box", missing: [{ family: "Made-up Serif", weight: 700 }] }] : [] });
      return true;
    }
    if (path === "/codex/fonts") {
      json(res, 200, {
        fonts: [
          {
            id: "f0f0f0f0f0f0f0f0",
            family: "Made-up Display",
            style: "Regular",
            weight: 400,
            path: "Fonts/MadeUpDisplay-Regular.ttf",
            state: "local",
            boxes: [{ name: "Lobby box", state: "fetching" }],
          },
        ],
      });
      return true;
    }
    return false;
  };
}
