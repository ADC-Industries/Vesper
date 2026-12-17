import { describe, expect, it } from "vitest";
import type { MissingFonts, UploadFinished } from "$protocol";
import { faceName, familyLabel, fontAdded, fontFiles, missingFontLines, missingFontsSummary, onFontAdded } from "./fonts";
import { uploadDoneText } from "../pages/library/upload";

describe("library fonts", () => {
  it("marks the library's families in the font pickers", () => {
    expect(familyLabel({ family: "Made-up Display", faces: [], library: true })).toBe("Made-up Display · library");
    expect(familyLabel({ family: "Made-up Sans", faces: [] })).toBe("Made-up Sans");
  });

  it("names faces in words", () => {
    expect(faceName({ family: "Made-up Serif", weight: 400 })).toBe("Made-up Serif");
    expect(faceName({ family: "Made-up Serif", weight: 700 })).toBe("Made-up Serif Bold");
    expect(faceName({ family: "Made-up Serif", weight: 400, italic: true })).toBe("Made-up Serif Italic");
    expect(faceName({ family: "Made-up Serif", weight: 300, italic: true })).toBe("Made-up Serif Light Italic");
  });

  it("says per box which fonts are missing", () => {
    const r: MissingFonts = {
      boxes: [
        { name: "Front box", thisBox: true, missing: [{ family: "Made-up Serif", weight: 700 }] },
        {
          name: "Lobby box",
          missing: [
            { family: "Made-up Serif", weight: 700 },
            { family: "Made-up Script", weight: 400, italic: true },
          ],
        },
        { name: "Quiet box", missing: [] },
      ],
    };
    expect(missingFontLines(r)).toEqual(["Front box (this box): Made-up Serif Bold missing", "Lobby box: Made-up Serif Bold, Made-up Script Italic missing"]);
    expect(missingFontsSummary(r)).toBe("2 boxes lack fonts");
    expect(missingFontsSummary({ boxes: [r.boxes[1]!] })).toBe("A box lacks fonts");
    expect(missingFontLines({ boxes: [] })).toEqual([]);
    expect(missingFontsSummary(null)).toBe("");
  });

  it("takes font files only", () => {
    const f = (name: string) => new File(["x"], name);
    expect(fontFiles([f("Made-up.TTF"), f("b.otf"), f("c.ttc"), f("d.jpg"), f(".hidden.ttf"), f("e.woff2")]).map((x) => x.name)).toEqual(["Made-up.TTF", "b.otf", "c.ttc"]);
  });

  it("tells the font pickers when a font was added", () => {
    let n = 0;
    const off = onFontAdded(() => n++);
    fontAdded();
    off();
    fontAdded();
    expect(n).toBe(1);
  });

  it("says a finished font upload in words", () => {
    const font = { id: "f1", family: "Made-up Display", style: "Regular", weight: 400, path: "Fonts/x.ttf", state: "local" } as const;
    const done = (deduplicated: boolean): UploadFinished => ({ collection: "c1", revision: "", deduplicated, font });
    expect(uploadDoneText(done(false))).toBe("Font added");
    expect(uploadDoneText(done(true))).toBe("Font already in the library");
  });
});
