// The "Check Ready" check (`POST /playlists/{id}/ready-check`): all clear, or, with
// `readyStub.mode = "problems"` (its shots), something wrong in most areas. All made up.

/** What the check answers: "clear" or "problems". */
export const readyStub = { mode: "clear" };

const ok = (area, text) => ({ area, severity: "ok", text });

export default function readyRoutes({ fx, json }) {
  return (req, res, { path }) => {
    const m = /^\/playlists\/([^/]+)\/ready-check$/.exec(path);
    if (!m || req.method !== "POST") return false;
    const p = fx.get(`playlists__${m[1]}`);
    const items = (p?.items ?? []).filter((i) => i.kind.type !== "header");
    const at = (n) => items[n % items.length];
    const findings =
      readyStub.mode === "clear"
        ? [
            ok("items", "Every item in the playlist can be shown."),
            ok("media", "All its media are on this server."),
            ok("fonts", "Every font it uses is installed."),
            ok("inputs", "The cameras it uses are on the network."),
            ok("outputs", "Every screen is being sent out."),
            ok("displays", "Every display box answers."),
            ok("storage", "The server has enough disk space: 412.6 GB free."),
            ok("backups", "The backups are up to date."),
          ]
        : [
            { area: "items", severity: "problem", text: `“${at(1).displayName}” isn't in the library any more.`, item: at(1).id },
            { area: "media", severity: "problem", text: `2 media files of “${at(2).displayName}” can't be found.`, item: at(2).id },
            { area: "inputs", severity: "problem", text: "“Pulpit Camera” isn't on the network. Is it switched on?", item: at(0).id, place: "videoInputs" },
            { area: "outputs", severity: "problem", text: "The screen “Front” doesn't reach its display (Projector). Is it plugged in and switched on?", place: "screens" },
            { area: "displays", severity: "problem", text: "The display box “Lobby” doesn't answer. Is it switched on?", place: "displays" },
            { area: "fonts", severity: "warning", text: `The font Made-up Serif Bold isn't on this server, so “${at(0).displayName}” and 2 more will look different.`, item: at(0).id },
            { area: "backups", severity: "warning", text: "The last nightly backup is 5 days old.", place: "backups" },
            ok("storage", "The server has enough disk space: 412.6 GB free."),
          ];
    json(res, 200, { playlist: m[1], name: p?.name ?? "", checkedAt: "2026-12-26T18:00:00Z", findings });
    return true;
  };
}
