// Transcripts of recordings (`/transcripts…`, protocol README), synthetic: any item is a file;
// those named in `recordings` are desk recordings with tracks, `videos` are videos (`tracks`: with
// two sound tracks; `mute`: without sound). One made goes through its progress
// by itself in about four seconds. Cantor's stub uses these routes too.
//
// Stub control (not part of the API): `POST /api/v1/__stub/transcripts` with any of
//   {"busy": "A service is on…"} (null: not), {"models": ["small.en"]} (those on the server),
//   {"unavailable": "why"}, {"downloading": 0.4} (small.en on its way; it stays there),
//   {"progress": 0.4} (a job under way stays there), {"kept": {"<item>": [{track, language}]}}.

const MODELS = [
  ["tiny.en", 75, "fastest, least accurate"],
  ["base.en", 142, "a small machine"],
  ["small.en", 466, "a good CPU (8 threads or more)"],
  ["base", 142, "many languages, a small machine"],
  ["small", 466, "many languages, a good CPU"],
];
const TEXT = [
  "Good morning everyone, and welcome.",
  "It is good to see so many of you on such a cold day.",
  "Today we are going to talk about looking after a garden.",
  "Some of you know that the garden behind the hall was empty for a long time.",
  "Nothing grew there, and nobody expected anything to.",
  "Then a few people started coming on Saturdays, with a spade and a flask of tea.",
  "They did not make a plan. They began with one corner.",
  "By the summer there were beans along the fence, and the children had their own row.",
  "What I take from it is that small things, done again and again, add up.",
  "So this week, find one corner that you can look after.",
  "It does not have to be big, and nobody has to see it.",
  "Let us take a moment of quiet, and then we will sing together.",
];
const LINES = TEXT.map((text, i) => ({ startMs: 1200 + i * 6400, endMs: 6900 + i * 6400, text }));
const TRACKS = [{ track: 0, name: "Pastor" }, { track: 1, name: "Reader" }, { track: 2, name: "Piano" }];

/** Silence as a WAV, `seconds` long. */
function wav(seconds) {
  const n = 8000 * seconds;
  const b = Buffer.alloc(44 + n, 128);
  b.write("RIFF", 0);
  b.writeUInt32LE(36 + n, 4);
  b.write("WAVEfmt ", 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(8000, 24);
  b.writeUInt32LE(8000, 28);
  b.writeUInt16LE(1, 32);
  b.writeUInt16LE(8, 34);
  b.write("data", 36);
  b.writeUInt32LE(n, 40);
  return b;
}

const NO_SOUND = "This video has no sound, so there is nothing to write out.";
const FILE_TRACKS = [{ track: 0, name: "Track 1: English" }, { track: 1, name: "Track 2: Spanish" }];

export function transcriptsStub({ recordings = {}, sounds = {}, videos = {} } = {}) {
  const files = { ...sounds, ...Object.fromEntries(Object.entries(videos).map(([id, v]) => [id, v.name])) };
  return ({ fx, json, apiError }) => {
    const server = fx.get("server");
    if (server && !server.capabilities.includes("transcripts")) server.capabilities.push("transcripts");
    let c = { busy: null, models: ["base.en"], unavailable: null, downloading: null, progress: null, kept: {}, job: null, jobs: [] };
    let next = 1;
    const read = (req) =>
      new Promise((ok) => {
        let body = "";
        req.on("data", (d) => (body += d));
        req.on("end", () => ok(body ? JSON.parse(body) : {}));
      });
    const item = (id) => ({ item: id, title: recordings[id] ?? files[id] ?? "Morning talk", recording: id in recordings, seconds: 80, tracks: id in recordings ? TRACKS : videos[id]?.tracks ? FILE_TRACKS : [], kept: c.kept[id] ?? [], ...(videos[id]?.mute ? { problem: NO_SOUND } : {}) });
    const status = () => {
      for (const j of c.jobs) {
        if (j.state !== "running") continue;
        j.progress = c.progress ?? Math.min(1, (Date.now() - j.t0) / 4000);
        j.text = TEXT[Math.min(TEXT.length - 1, Math.floor(j.progress * TEXT.length))];
        if (j.progress < 1) continue;
        j.state = "done";
        const k = { track: j.track, language: j.language };
        c.kept[j.item] = [...(c.kept[j.item] ?? []).filter((x) => x.track !== k.track || x.language !== k.language), k];
      }
      return {
        available: !c.unavailable,
        ...(c.unavailable ? { problem: c.unavailable } : {}),
        ...(c.busy ? { busy: c.busy } : {}),
        models: MODELS.map(([name, sizeMb, note]) => ({ name, sizeMb, note, englishOnly: name.endsWith(".en"), installed: c.models.includes(name) })),
        languages: [{ code: "en", name: "English" }, { code: "es", name: "Spanish" }, { code: "fr", name: "French" }],
        ...(c.downloading !== null ? { download: { model: "small.en", downloaded: Math.round(466e6 * c.downloading), size: 466e6 } } : {}),
        jobs: c.jobs.map(({ t0, ...j }) => j),
      };
    };
    return (req, res, { path, parts, query }) => {
      if (path === "/__stub/transcripts" && req.method === "POST") {
        read(req).then((b) => {
          c = { ...c, ...b };
          json(res, 200, status());
        });
        return true;
      }
      const file = path.match(/^\/media\/([^/]+)$/)?.[1];
      if (file && file in files) {
        const asset = { schemaVersion: 2, id: file, kind: file in videos ? "video" : "audio", name: files[file], status: "online", location: { type: "library", id: file } };
        return json(res, 200, { asset, online: true }), true;
      }
      if (parts[0] !== "transcripts") return false;
      if (parts.length === 1) return json(res, 200, status()), true;
      if (parts[1] === "jobs") {
        c.jobs = c.jobs.map((j) => (j.job === Number(parts[2]) ? { ...j, state: "cancelled" } : j));
        return res.writeHead(204).end(), true;
      }
      if (parts[1] === "models") {
        c.downloading = req.method === "POST" ? 0.42 : null;
        return res.writeHead(204).end(), true;
      }
      const id = decodeURIComponent(parts[2] ?? "");
      if (parts.length === 3) return json(res, 200, item(id)), true;
      if (parts[3] === "sound") {
        if (parts.length === 4) return json(res, 200, { seconds: 80, pieceSeconds: 10, pieces: 8 }), true;
        const b = wav(10);
        res.writeHead(200, { "Content-Type": "audio/wav", "Content-Length": b.length });
        return res.end(b), true;
      }
      const k = { track: query.get("track") === null ? null : Number(query.get("track")), language: query.get("language") ?? "en" };
      const same = (x) => x.track === k.track && x.language === k.language;
      if (req.method === "POST") {
        read(req).then((b) => {
          if (c.busy) return apiError(res, 409, "conflict", c.busy);
          const j = { job: next++, item: id, track: b.track ?? null, language: b.language ?? "en", model: b.model, state: "running", progress: 0, text: "", t0: Date.now() };
          c.jobs.push(j);
          const { t0, ...out } = j;
          json(res, 202, out);
        });
        return true;
      }
      if (!(c.kept[id] ?? []).some(same)) return apiError(res, 404, "notFound", "there is no transcript of this yet"), true;
      if (req.method === "DELETE") {
        c.kept[id] = c.kept[id].filter((x) => !same(x));
        return json(res, 200, item(id)), true;
      }
      if (query.get("format")) {
        res.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" });
        return res.end(TEXT.join("\n")), true;
      }
      return json(res, 200, { item: id, ...k, model: "base.en", madeMs: 1_766_000_000_000, lines: LINES }), true;
    };
  };
}

/** Oriel's: the walk-in music bin's files and the motion loops. */
export default transcriptsStub({
  sounds: { "106ee9f3-d80a-4fab-b9ad-dc71bfc8be08": "Gentle Piano Loop", "1d638e5e-ee5d-49dc-8dad-dcdf78553bd7": "Acoustic Morning", "8d93225b-6592-4e9f-b553-add6d7879e97": "Quiet Strings" },
  videos: { "fb858646-3e6e-4a8a-8ccd-4542e8ad348f": { name: "Particles Rising", tracks: true }, "05e38823-5b73-4cc9-b044-6045eba5f1a0": { name: "Light Leaks", mute: true } },
});
