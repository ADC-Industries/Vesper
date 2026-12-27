import { describe, expect, it } from "vitest";
import type { TranscriptJob, TranscriptsStatus } from "$protocol";
import { transcriptBadge, transcriptBlocked } from "./transcripts";

describe("a recording's transcript", () => {
  it("needs a finished recording in the media library", () => {
    expect(transcriptBlocked({ growing: false, place: "library", libraryId: "a" })).toBeNull();
    expect(transcriptBlocked({ growing: true, place: "library", libraryId: "a" })).toMatch(/Stop/);
    expect(transcriptBlocked({ growing: false, place: "folder", libraryId: undefined })).toMatch(/media library/);
    expect(transcriptBlocked({ growing: false, place: "library", libraryId: undefined })).toMatch(/still/);
  });
  it("shows on its row", () => {
    const job = { state: "running", progress: 0.426 } as TranscriptJob;
    expect(transcriptBadge([], null, null)).toBeNull();
    expect(transcriptBadge(undefined, null, null)).toBeNull();
    expect(transcriptBadge(["en"], null, null)).toBe("Has a transcript");
    expect(transcriptBadge(["en"], job, null)).toBe("Transcript being made: 43 %");
    expect(transcriptBadge([], job, { busy: "A service is on." } as TranscriptsStatus)).toBe("Transcript paused at 43 %");
    expect(transcriptBadge([], { ...job, state: "queued" }, null)).toBe("Transcript waiting");
  });
});
