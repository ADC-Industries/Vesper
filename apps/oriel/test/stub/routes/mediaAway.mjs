// A document's media that isn't on this box yet: with it on, "Harbor Light"'s Chorus slide gets
// a media cue for "Soft Bokeh", a file the library stub lists as not on this box (another
// campus has it), so the Show page's tile shows that state. The stub's thumbnail draws the
// slide without it, as the server does. Off by default. Control: `POST /__stub/mediaAway {on}`.

const HARBOR = "646adb7f-d239-4489-bd2a-07a96e09294c";
const SOFT_BOKEH = "491c6c0c-8467-4c95-96de-8d9c6a6e321f";
const CUE = "5eed0000-0000-4000-8000-00000000a7a7";

const body = (req) =>
  new Promise((resolve) => {
    let b = "";
    req.on("data", (d) => (b += d));
    req.on("end", () => {
      try {
        resolve(JSON.parse(b || "{}"));
      } catch {
        resolve({});
      }
    });
  });

export default function mediaAwayRoutes({ fx, json, push }) {
  const slide = () => fx.get(`presentations__${HARBOR}`)?.sections?.[1]?.slides?.[0] ?? null;
  return (req, res, { path }) => {
    if (path !== "/__stub/mediaAway" || req.method !== "POST") return false;
    void body(req).then((b) => {
      const s = slide();
      if (s) {
        const rest = (s.actions ?? []).filter((a) => a.id !== CUE);
        s.actions = b.on ? [...rest, { id: CUE, name: "Soft Bokeh", kind: { type: "media", asset: SOFT_BOKEH } }] : rest;
        push({ type: "documentChanged", kind: "presentation", id: HARBOR, change: "changed" });
      }
      json(res, 200, {});
    });
    return true;
  };
}
