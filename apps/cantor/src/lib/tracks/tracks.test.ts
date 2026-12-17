import { describe, expect, it } from "vitest";
import type { CantorTrack } from "$protocol";
import {
  barBeat,
  barToSeconds,
  countIn,
  currentTrack,
  descriptionOf,
  earOnlyChannels,
  earWarnings,
  firstDescription,
  folderName,
  fromTrackJson,
  guessRole,
  jump,
  moveIn,
  playerAt,
  readPatch,
  readPlayer,
  rolesOf,
  sectionAt,
  startCurrent,
  stop,
} from "./tracks";

// The desk's `player` as IDN's desk reports it (shape seen on IDN v0.4.32-Beta67).
const deskPlayer = {
  player: {
    counting_in: false,
    current: 0,
    error: null,
    looping: { from_s: 4.0, section: { id: 2, name: "Chorus" }, to_s: 8.0 },
    playing: true,
    position_s: 4.5,
    queued: null,
    roles: ["click", "bass"],
    section: { id: 2, name: "Chorus" },
    track: "Song A",
    tracks: [
      {
        count_in: "desk",
        folder: "Song A",
        name: "Song A",
        ready: true,
        seconds: 8.0,
        sections: [
          { at_s: 0.0, id: 1, name: "Verse", kind: null, color: null },
          { at_s: 4.0, id: 2, name: "Chorus", kind: "chorus", color: "#ff0000" },
        ],
        tempo_bpm: 120.0,
        time_signature: [4, 4],
      },
    ],
    underruns: 0,
    unpatched: [],
  },
  settings: { player_patch: { click: 1, bass: 2, odd: "x" }, channels: [{ iem_only: true }, {}, { iem_only: false }] },
};

describe("the player's state", () => {
  it("is read defensively", () => {
    const p = readPlayer(deskPlayer)!;
    expect(p.track).toBe("Song A");
    expect(p.playing).toBe(true);
    expect(p.looping).toEqual({ from: 4, to: 8, name: "Chorus" });
    expect(p.section?.name).toBe("Chorus");
    const t = currentTrack(p)!;
    expect(t.sections.map((s) => s.name)).toEqual(["Verse", "Chorus"]);
    expect(t.tempo).toBe(120);
    expect(readPlayer({ player: null })).toBeNull();
    expect(readPlayer(null)).toBeNull();
    expect(readPlayer({ player: { tracks: [{}], playing: "yes" } })!.playing).toBe(false);
  });

  it("moves between reads, turning in a looped section", () => {
    const p = readPlayer(deskPlayer)!;
    expect(playerAt(p, 1000, 2000)).toBeCloseTo(5.5);
    // 4.5 + 4.0 = 8.5 → past the loop's end: 4.5 again.
    expect(playerAt(p, 0, 4000)).toBeCloseTo(4.5);
    expect(playerAt({ ...p, playing: false }, 0, 4000)).toBe(4.5);
  });

  it("counts bars and beats", () => {
    expect(barBeat(0, 120, [4, 4])).toEqual({ bar: 1, beat: 1 });
    expect(barBeat(2.6, 120, [4, 4])).toEqual({ bar: 2, beat: 2 });
    expect(barBeat(3, 90, [3, 4])).toEqual({ bar: 2, beat: 2 });
    expect(barBeat(3, null, [4, 4])).toBeNull();
    expect(barToSeconds(3, 120, [4, 4])).toBe(4);
    const t = currentTrack(readPlayer(deskPlayer))!;
    expect(sectionAt(t, 3.9)?.name).toBe("Verse");
    expect(sectionAt(t, 4)?.name).toBe("Chorus");
  });
});

describe("commands", () => {
  it("start with the track's own count-in, else the desk's click", () => {
    expect(startCurrent({ countIn: "own" }, 2)).toEqual({ cmd: "player_play", body: {} });
    expect(startCurrent({ countIn: "desk" }, 2)).toEqual({ cmd: "player_count_in", body: { bars: 2 } });
    expect(countIn(20).body).toEqual({ bars: 8 });
    expect(stop(99).body).toEqual({ fade_s: 10 });
    expect(jump("Bridge", false).body).toEqual({ section: "Bridge", now: false });
  });

  it("move a track in the set list", () => {
    expect(moveIn(["a", "b", "c"], "b", -1)).toEqual(["b", "a", "c"]);
    expect(moveIn(["a", "b", "c"], "c", 1)).toEqual(["a", "b", "c"]);
  });
});

describe("the patch", () => {
  it("reads roles and the channels for the ears only, and warns of a click the room would hear", () => {
    expect(readPatch(deskPlayer)).toEqual({ click: 1, bass: 2 });
    expect(earOnlyChannels(deskPlayer)).toEqual([1]);
    expect(earWarnings({ click: 1, guide: 3, bass: 2 }, [1])).toEqual([{ role: "guide", channel: 3 }]);
    const tracks = [
      { folder: "A", stems: [{ file: "c.wav", role: "click", name: "", channels: 1 }, { file: "b.wav", role: "bass", name: "", channels: 1 }] },
      { folder: "B", stems: [{ file: "g.wav", role: "guide", name: "", channels: 1 }, { file: "c.wav", role: "click", name: "", channels: 1 }] },
    ];
    expect(rolesOf(tracks)).toEqual(["click", "bass", "guide"]);
    expect(rolesOf(tracks, ["B"])).toEqual(["guide", "click"]);
  });
});

describe("describing a track", () => {
  it("guesses each stem's role from its file name", () => {
    expect(guessRole("01 Click.wav")).toBe("click");
    expect(guessRole("Guide Vocal.WAV")).toBe("guide");
    expect(guessRole("Drums L.wav")).toBe("drums");
    expect(guessRole("BGV.wav")).toBe("vocals");
    expect(guessRole("Synth Pad.wav")).toBe("keys");
    expect(guessRole("Mystery.wav")).toBe("other");
    expect(folderName("  ..Way/Maker: (Bb) ")).toBe("Way Maker  (Bb)");
  });

  it("starts from the files, or from the folder's own track.json", () => {
    const d = firstDescription("Song A", ["click.wav", "bass.wav"]);
    expect(d.stems.map((s) => s.role)).toEqual(["click", "bass"]);
    expect(d.timeSignature).toEqual([4, 4]);
    const j = fromTrackJson(
      { name: "Song A", tempo_bpm: 72, time_signature: [6, 8], count_in: "own", stems: [{ file: "click.wav", role: "Click" }, { file: "gone.wav", role: "keys" }], sections: [{ name: "Intro", at: 0 }] },
      "Song A",
      ["click.wav", "bass.wav"],
    )!;
    expect(j.countIn).toBe("own");
    expect(j.stems).toEqual([{ file: "click.wav", role: "click", name: "", channels: 0 }]);
    expect(j.timeSignature).toEqual([6, 8]);
    expect(fromTrackJson({ stems: [] }, "x", [])).toBeNull();
    const t: CantorTrack = {
      folder: "Song A",
      name: "Song A",
      seconds: 8,
      timeSignature: [4, 4],
      countIn: "desk",
      stems: [{ file: "click.wav", role: "click", name: "Click", channels: 1 }],
      sections: [],
      files: ["click.wav", "keys.wav"],
      described: true,
    };
    expect(descriptionOf(t).stems.map((s) => `${s.file}:${s.role}`)).toEqual(["click.wav:click", "keys.wav:keys"]);
  });
});
