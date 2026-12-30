// Transcripts of recordings: which model is offered, the line being heard, the search.
import { describe, expect, it } from "vitest";
import type { TranscriptItem, TranscriptJob, TranscriptLine, TranscriptModel, TranscriptsStatus } from "$protocol";
import { jobFor, keptLabel, lineAt, markText, modelLabel, modelsFor, pickModel, sameKept, searchLines, trackChoices, transcriptClock, transcriptFileName } from "../transcripts";

const model = (name: string, installed = false): TranscriptModel => ({ name, sizeMb: name.startsWith("small") ? 466 : 1500, note: "accurate", englishOnly: name.endsWith(".en"), installed });
const line = (startMs: number, text: string): TranscriptLine => ({ startMs, endMs: startMs + 900, text });
const job = (n: number, item: string, state: TranscriptJob["state"]): TranscriptJob => ({ job: n, item, track: null, language: "en", model: "small.en", state, progress: 0.5, text: "" });

describe("the speech model", () => {
  it("is the best one on the server, else the one to download", () => {
    const all = ["tiny.en", "base.en", "small.en", "medium.en", "base", "small"];
    expect(pickModel(all.map((n) => model(n)), "en")).toBe("small.en");
    expect(pickModel(all.map((n) => model(n, n === "base.en" || n === "tiny.en")), "en")).toBe("base.en");
    // English-only models don't do for another language, installed or not.
    expect(pickModel(all.map((n) => model(n, n === "small.en")), "es")).toBe("small");
    expect(modelsFor(all.map((n) => model(n)), "auto").map((m) => m.name)).toEqual(["base", "small"]);
    expect(pickModel([], "en")).toBe("");
  });
  it("says what it costs to download", () => {
    expect(modelLabel(model("small.en"))).toBe("small.en · accurate · 466 MB download");
    expect(modelLabel(model("medium.en"))).toBe("medium.en · accurate · 1.5 GB download");
    expect(modelLabel(model("small.en", true))).toBe("small.en · accurate");
  });
});

describe("the text", () => {
  const lines = [line(1000, "Good morning"), line(4000, "The garden is open"), line(9000, "Good night, garden")];
  it("knows the line being heard", () => {
    expect([0, 1000, 3999, 4000, 8000, 99_000].map((t) => lineAt(lines, t))).toEqual([-1, 0, 0, 1, 1, 2]);
    expect(lineAt([], 5)).toBe(-1);
  });
  it("is searched", () => {
    expect(searchLines(lines, " GARDEN ")).toEqual([1, 2]);
    expect(searchLines(lines, "")).toEqual([0, 1, 2]);
    expect(markText("Good good day", "good")).toEqual(["", "Good", " ", "good", " day"]);
    expect(markText("Day", "x")).toEqual(["Day"]);
    expect(markText("Day", "")).toEqual(["Day"]);
  });
  it("has clocks and file names", () => {
    expect(transcriptClock(245_900)).toBe("4:05");
    expect(transcriptClock(3_729_000)).toBe("1:02:09");
    expect(transcriptFileName("Sunday 1/2: talk?", "srt")).toBe("Sunday 1 2 talk.srt");
    expect(transcriptFileName("//", "txt")).toBe("Transcript.txt");
  });
});

it("a kept transcript is named by what it is of", () => {
  const item: TranscriptItem = { item: "a", title: "T", recording: true, seconds: 5, tracks: [{ track: 1, name: "Pastor" }], kept: [] };
  const st = { languages: [{ code: "en", name: "English" }] } as TranscriptsStatus;
  expect(keptLabel({ track: null, language: "en" }, item, st)).toBe("Everything · English");
  expect(keptLabel({ track: 1, language: "sw" }, item, st)).toBe("Pastor · sw");
  expect(keptLabel({ track: null, language: "en" }, { ...item, recording: false }, st)).toBe("English");
  expect(sameKept({ track: 1, language: "en" }, { track: null, language: "en" })).toBe(false);
});

it("a file's sound tracks: the first is the file's own", () => {
  const st = { languages: [{ code: "en", name: "English" }] } as TranscriptsStatus;
  const file: TranscriptItem = { item: "a", title: "T", recording: false, seconds: 5, tracks: [{ track: 0, name: "Speaker" }, { track: 1, name: "Track 2: Spanish" }], kept: [] };
  expect(trackChoices(file)).toEqual([{ value: "", label: "Speaker" }, { value: "1", label: "Track 2: Spanish" }]);
  expect(trackChoices({ ...file, recording: true }).map((c) => [c.value, c.label])).toEqual([["", "Everything"], ["0", "Speaker"], ["1", "Track 2: Spanish"]]);
  expect(keptLabel({ track: null, language: "en" }, file, st)).toBe("Speaker · English");
  expect(keptLabel({ track: 1, language: "en" }, file, st)).toBe("Track 2: Spanish · English");
});

it("an item's job is the one that hasn't ended", () => {
  const st = { jobs: [job(1, "a", "done"), job(2, "b", "running"), job(3, "a", "queued")] } as TranscriptsStatus;
  expect(jobFor(st, "a")?.job).toBe(3);
  expect(jobFor(st, "c")).toBeNull();
  expect(jobFor(st, null)).toBeNull();
});
