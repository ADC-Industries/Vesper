import { describe, expect, it } from "vitest";
import type { AudioInputBinding, Look, LookImportPreview, LooksImported, PackageImported, PackagePreviewItem, Screen } from "$protocol";
import { applyChoices, collisionState, restoring, setRestore } from "../collisions";
import { classCounts, classCountsText } from "../packages";
import {
  audienceScreens,
  collectionCount,
  countText,
  defaultPicks,
  devicesHere,
  doubleMatches,
  inputDevicesText,
  noDeviceLine,
  serverWhat,
  initialMatch,
  lookWritten,
  remapOf,
  screensFor,
  serverIds,
  laterArrived,
  laterLooks,
  splitLater,
  stageScreens,
  usedScreens,
  themeFor,
  withLater,
  filterItems,
  importedBefore,
  importReport,
  pickedCount,
  pickedIds,
  progressText,
  reportFileName,
  reportText,
  setItem,
  setSection,
  tickState,
} from "../ppImport";
import type { PpPickSection, PpReport } from "../../tauri";

const sections: PpPickSection[] = [
  {
    key: "libraries",
    label: "Libraries",
    config: false,
    items: [
      { kind: "library", id: "L1", name: "Made-up Songs" },
      { kind: "presentation", id: "p1", name: "Paper Lanterns", group: "L1" },
      { kind: "presentation", id: "p2", name: "Quiet Harbour", group: "L1" },
      { kind: "library", id: "L2", name: "Readings" },
      { kind: "presentation", id: "p3", name: "Morning Psalm", group: "L2" },
    ],
  },
  { key: "playlists", label: "Playlists", config: false, items: [{ kind: "playlistNode", id: "pl1", name: "Week 1", group: "Sundays" }] },
  { key: "groups", label: "Groups", config: true, items: [{ kind: "globalGroup", id: "g1", name: "Chorus" }] },
  { key: "macros", label: "Macros", config: true, unavailable: "Not imported yet", items: [{ kind: "macro", id: "m1", name: "Walk-in" }] },
];
const libs = sections[0]!;

describe("ProPresenter import: the item picker", () => {
  it("ticks everything by default, the configuration only on the first import", () => {
    const first = defaultPicks(sections, true);
    expect([...first].sort()).toEqual(["L1", "L2", "g1", "p1", "p2", "p3", "pl1"]);
    const again = defaultPicks(sections, false);
    expect(again.has("g1")).toBe(false);
    expect(again.has("p1")).toBe(true);
    // A section a collection can't take is never ticked nor sent.
    expect(first.has("m1")).toBe(false);
    expect(pickedIds(new Set([...first, "m1"]), sections)).not.toContain("m1");
    expect(importedBefore({ collection: "c", sources: [{ program: "proPresenter", library: "x", documents: 3, lastImport: "2026-11-01T00:00:00Z" }] })).toBe(true);
    expect(importedBefore({ collection: "c", sources: [] })).toBe(false);
    expect(importedBefore(null)).toBe(false);
  });

  it("ticks a library with its presentations, and counts per section", () => {
    let on = setItem(new Set(), libs, libs.items[0]!, true);
    expect([...on].sort()).toEqual(["L1", "p1", "p2"]);
    expect(countText(on, libs)).toBe("2 of 3");
    expect(tickState(on, libs.items.filter((i) => i.group === "L1"))).toBe("all");
    on = setItem(on, libs, libs.items[1]!, false);
    expect(tickState(on, libs.items.filter((i) => i.group === "L1"))).toBe("some");
    on = setItem(on, libs, libs.items[2]!, false);
    expect(on.has("L1")).toBe(false);
    // A song ticked ticks its library.
    on = setItem(on, libs, libs.items[4]!, true);
    expect(on.has("L2")).toBe(true);
    expect(setSection(on, libs, false).size).toBe(0);
    expect(pickedCount(setSection(new Set(), libs, true), sections)).toBe(3);
  });

  it("searches names and folders, keeping a matching song's library", () => {
    expect(filterItems(libs, "harb").map((i) => i.id)).toEqual(["L1", "p2"]);
    expect(filterItems(libs, "readings").map((i) => i.id)).toEqual(["L2"]);
    expect(filterItems(sections[1]!, "sundays").map((i) => i.id)).toEqual(["pl1"]);
    expect(filterItems(libs, " ")).toBe(libs.items);
    // Ticking a section during a search ticks what is shown.
    const on = setSection(new Set(), libs, true, filterItems(libs, "harb"));
    expect([...on].sort()).toEqual(["L1", "p2"]);
  });

  it("says what step is under way", () => {
    expect(progressText(null, "Hall")).toBe("Starting…");
    expect(progressText({ phase: "hash", done: 0, total: 0 }, "Hall")).toBe("Reading the media files…");
    expect(progressText({ phase: "upload", done: 5 * 1024 * 1024, total: 10 * 1024 * 1024 }, "Hall")).toBe("Sending to Hall… 5.0 MB of 10.0 MB");
    expect(progressText({ phase: "have", done: 0, total: 3 }, "Hall")).toBe("Asking Hall which media files it has…");
  });
});

describe("ProPresenter import: re-imports and the report", () => {
  const items: PackagePreviewItem[] = [
    { kind: "presentation", id: "a", name: "Same", class: "identical" },
    { kind: "presentation", id: "b", name: "Changed There", class: "updated" },
    { kind: "presentation", id: "c", name: "Edited Here", class: "editedHere" },
    { kind: "presentation", id: "d", name: "Both", class: "conflict", defaultChoice: "keepExisting" },
    { kind: "presentation", id: "e", name: "Deleted Here", class: "deletedHere", defaultChoice: "keepExisting" },
  ];

  it("lists the deleted ones unticked, restored only when ticked", () => {
    const s = collisionState(items);
    expect(s.deleted.map((i) => i.id)).toEqual(["e"]);
    expect(restoring(s, items[4]!)).toBe(false);
    expect(applyChoices(s)).toEqual({});
    const t = setRestore(s, items[4]!, true);
    expect(applyChoices(t)).toEqual({ decisions: [{ kind: "presentation", id: "e", choice: "replace" }] });
    expect(applyChoices(setRestore(t, items[4]!, false))).toEqual({});
    expect(classCountsText(classCounts(items), "ProPresenter")).toBe(
      "0 new, 1 already there, 1 changed in ProPresenter, 1 edited here, 1 changed on both sides, 1 deleted here",
    );
    // Send to's words stay.
    expect(classCountsText(classCounts([{ kind: "presentation", id: "x", name: "X", class: "conflict" }]))).toBe("0 new, 0 already there, 1 different here");
  });

  it("reports what came of it and what didn't come over", () => {
    const r: PackageImported = {
      collection: "c",
      created: false,
      added: 3,
      replaced: 0,
      same: 4,
      kept: 1,
      keptBoth: 1,
      media: 2,
      updated: 2,
      keptHere: 1,
      notRestored: 1,
      skipped: [{ kind: "presentation", id: "z", name: "Broken", reason: "invalid" }],
      tidied: [{ kind: "presentation", id: "y", name: "Walk-in Loop", reason: "an action was left out: 127.0.0.1:5556 is this machine" }],
    };
    const report: PpReport = {
      counts: {},
      missingMedia: [],
      unsupportedActions: { "action.audienceLook": 3 },
      unmappedFeatures: { "slide.buildIn": 7 },
      fonts: [
        { family: "Made-up Sans", uses: 4, availability: "proprietary", substitute: "Open Sans" },
        { family: "Free Font", uses: 2, availability: "free", substitute: null },
      ],
      parseFailures: [{ file: "Libraries/Bad.pro", error: "not protobuf" }],
    };
    const v = importReport(r, [{ name: "Walk-in", reason: "not found on this computer" }], report);
    expect(v.counts.map((c) => [c.label, c.n])).toEqual([
      ["Added", 4],
      ["Updated (changed in ProPresenter)", 2],
      ["Kept (edited here)", 1],
      ["Kept as they were", 1],
      ["Already there", 4],
      ["Not restored (deleted here)", 1],
      ["Skipped", 1],
      ["Media files", 2],
    ]);
    expect(v.fonts).toEqual([{ family: "Made-up Sans", substitute: "Open Sans" }]);
    expect(v.noEquivalent.map((f) => f.feature)).toEqual(["slide.buildIn", "action.audienceLook"]);
    const text = reportText(v, { library: "Made-up Church", folder: "/tmp/ProPresenter", target: "Hall ▸ Songs", at: new Date("2026-12-01T20:00:00Z") });
    expect(text).toContain("- Updated (changed in ProPresenter): 2");
    expect(text).toContain("## Media files not found (1)\n\n- Walk-in: not found on this computer");
    expect(text).toContain("Made-up Sans → Open Sans");
    expect(text).toContain("Libraries/Bad.pro: not protobuf");
    // Review 5: a presentation imported with an action left out says so.
    expect(text).toContain("## Actions changed on the way in (1)\n\n- Walk-in Loop: an action was left out");
    expect(reportFileName(new Date(2026, 11, 1))).toBe("ProPresenter import 2026-12-01.txt");
  });
});

describe("ProPresenter import: looks onto a Vesper", () => {
  const withLooks: PpPickSection[] = [
    ...sections,
    { key: "looks", label: "Looks", config: true, server: true, items: [{ kind: "look", id: "k1", name: "Lyrics" }, { kind: "look", id: "k2", name: "Key feed" }] },
    { key: "masks", label: "Masks", config: true, server: true, items: [{ kind: "mask", id: "mk1", name: "Logo" }] },
  ];
  const scan = {
    screens: [
      { id: "s1", name: "Front", stage: false },
      { id: "s2", name: "Side Screens", stage: false },
      { id: "s3", name: "Stage", stage: true },
      { id: "s4", name: "Lobby", stage: false },
    ],
    lookUses: [
      { look: "k1", screens: ["s2", "s1"], masks: ["mk1"] },
      { look: "k2", screens: ["s4"], masks: [] },
    ],
  };
  const server = [
    { id: "v1", name: "front", kind: { type: "audience" } },
    { id: "v2", name: "Side screens ", kind: { type: "audience" } },
    { id: "v3", name: "Side", kind: { type: "audience" } },
    { id: "v4", name: "Lobby", kind: { type: "stage" } },
  ] as unknown as Screen[];

  it("sends looks and masks to the server, the rest to the collection", () => {
    const on = new Set(["k1", "mk1", "g1"]);
    expect(serverIds(on, withLooks)).toEqual(["k1", "mk1"]);
    expect(collectionCount(on, withLooks)).toBe(1);
    expect(collectionCount(new Set(["k1"]), withLooks)).toBe(0);
    // The ticked looks' screens, in the library's order.
    expect(usedScreens(scan, new Set(["k1"])).map((s) => s.id)).toEqual(["s1", "s2"]);
    expect(usedScreens(scan, new Set(["mk1"]))).toEqual([]);
  });

  it("preselects only a server audience screen of the same name, ignoring case", () => {
    const used = usedScreens(scan, new Set(["k1", "k2"]));
    expect(audienceScreens(server).map((s) => s.id)).toEqual(["v1", "v2", "v3"]);
    // "Lobby" is a stage screen there: not offered; "Side" is no exact match for "Side Screens".
    expect(initialMatch(used, server)).toEqual({ s1: "v1", s2: "v2", s4: null });
    expect(doubleMatches({ s1: "v1", s2: "v1", s4: null })).toEqual(["v1"]);
    expect(doubleMatches({ s1: "v1", s2: null })).toEqual([]);
  });

  it("matches stage screens to the server's stage screens only, on the same name", () => {
    const withStage = { ...scan, lookUses: [...scan.lookUses, { look: "k3", screens: ["s1", "s3", "s5"], masks: [] }], screens: [...scan.screens, { id: "s5", name: "Lobby Monitor", stage: true }] };
    // Audience screens first, then the stage screens.
    const used = usedScreens(withStage, new Set(["k3"]));
    expect(used.map((s) => s.id)).toEqual(["s1", "s3", "s5"]);
    const here = [...server, { id: "v5", name: "STAGE", kind: { type: "stage" } }, { id: "v6", name: "Front", kind: { type: "stage" } }] as unknown as Screen[];
    expect(stageScreens(here).map((s) => s.id)).toEqual(["v4", "v5", "v6"]);
    expect(screensFor({ stage: true }, here).map((s) => s.id)).toEqual(["v4", "v5", "v6"]);
    expect(screensFor({ stage: false }, here).map((s) => s.id)).toEqual(["v1", "v2", "v3"]);
    // "Stage" → the stage screen "STAGE"; "Front" (audience) never → the stage screen "Front";
    // "Lobby Monitor" has no exact match: not used.
    expect(initialMatch(used, here)).toEqual({ s1: "v1", s3: "v5", s5: null });
  });

  it("sets the stage themes whose stage layouts the package brings after it", () => {
    const st = (screen: string, id: string, name?: string) => ({ screen, layout: name ? { id, name } : { id } });
    const looks = [
      { id: "k1", name: "Worship", stageScreens: [st("v4", "sl-band", "Band"), st("v5", "sl-new", "Speaker")] },
      { id: "k2", name: "Sermon", stageScreens: [st("v4", "sl-new2", "Notes")] },
      { id: "k3", name: "Plain" },
    ] as unknown as Look[];
    // The server has "Band" by ID and "notes" by name: only "Speaker" waits.
    const layouts = [
      { id: "sl-band", name: "Band" },
      { id: "sl-other", name: "notes" },
    ];
    const split = splitLater(looks, { layouts, themes: [] });
    expect(split.looks[0]!.stageScreens).toEqual([st("v4", "sl-band", "Band")]);
    expect(split.looks[1]).toBe(looks[1]);
    expect(split.looks[2]).toBe(looks[2]);
    expect(split.later).toEqual({ k1: { stage: [st("v5", "sl-new", "Speaker")] } });
    expect(laterArrived(split.later, { layouts, themes: [] })).toBe(false);
    expect(laterArrived(split.later, { layouts: [...layouts, { id: "sl-x", name: "SPEAKER" }], themes: [] })).toBe(true);
    // Nothing on the server yet: the look goes without stage themes.
    const none = splitLater(looks, { layouts: [], themes: [] });
    expect("stageScreens" in none.looks[0]!).toBe(false);
    expect(Object.keys(none.later)).toEqual(["k1", "k2"]);

    // Which looks the first import wrote: new, sameName replaced (remapped), conflict kept.
    const preview: LookImportPreview = {
      items: [
        { kind: "look", id: "k1", name: "Worship", class: "sameName", existing: { id: "x1", name: "worship" }, defaultChoice: "keepBoth" },
        { kind: "look", id: "k2", name: "Sermon", class: "conflict", defaultChoice: "keepExisting" },
        { kind: "look", id: "k4", name: "Gone", class: "new" },
      ] as PackagePreviewItem[],
    };
    let c = collisionState(preview.items);
    c = { ...c, choices: { "look:k1": "replace", "look:k2": "keepExisting" }, asked: 1 };
    const result: LooksImported = { added: 1, replaced: 1, same: 0, kept: 1, keptBoth: 0, skipped: [{ kind: "look", id: "k4", name: "Gone", reason: "made-up" }], remapped: [{ from: "k1", to: "x1" }] };
    expect(lookWritten(preview, c, result, "k1")).toBe(true);
    expect(lookWritten(preview, c, result, "k2")).toBe(false);
    expect(lookWritten(preview, c, result, "k4")).toBe(false);
    expect(lookWritten(preview, c, result, "nope")).toBe(false);
    // The second import: the stored look (under its ID there) with the waiting stage themes.
    const stored = [
      { id: "x1", name: "Worship", stageScreens: [st("v4", "sl-band", "Band"), st("v5", "sl-old")] },
      { id: "k2", name: "Sermon (theirs)" },
    ] as unknown as Look[];
    const again = laterLooks(none.later, stored, preview, c, result);
    expect(again).toEqual([{ id: "x1", name: "Worship", stageScreens: [st("v4", "sl-band", "Band"), st("v5", "sl-new", "Speaker")] }]);
    expect(withLater({ id: "k3" } as Look, { stage: [st("v4", "a")] }).stageScreens).toEqual([st("v4", "a")]);
  });

  it("sets the Theme rows whose themes the package brings after it", () => {
    const row = (theme: string) => ({ theme: { id: theme, name: "Made-up" }, slide: "ts-1" });
    const looks = [
      {
        id: "k1",
        name: "Worship",
        screens: [
          { screen: "v1", templateOverride: row("th-here"), mask: "m1" },
          { screen: "v2", templateOverride: row("th-new"), layers: { slide: false } },
          { screen: "v3", templateOverride: row("th-new") },
        ],
      },
      { id: "k2", name: "Plain", screens: [{ screen: "v1", templateOverride: row("th-here") }] },
    ] as unknown as Look[];
    const have = { layouts: [], themes: [{ id: "th-here", name: "Here", slides: [{ id: "ts-1" }] }] };
    const split = splitLater(looks, have);
    // The rows naming a theme the server hasn't go without it (the rest of the entry stays).
    expect(split.looks[0]!.screens).toEqual([
      { screen: "v1", templateOverride: row("th-here"), mask: "m1" },
      { screen: "v2", layers: { slide: false } },
      { screen: "v3" },
    ]);
    expect(split.looks[1]).toBe(looks[1]);
    expect(split.later).toEqual({
      k1: {
        themes: [
          { screen: "v2", templateOverride: row("th-new") },
          { screen: "v3", templateOverride: row("th-new") },
        ],
      },
    });
    expect(laterArrived(split.later, have)).toBe(false);
    // The theme alone isn't enough: its template slide too.
    expect(laterArrived(split.later, { layouts: [], themes: [{ id: "th-new", slides: [{ id: "ts-other" }] }] })).toBe(false);
    expect(laterArrived(split.later, { layouts: [], themes: [{ id: "th-new", slides: [{ id: "ts-1" }] }] })).toBe(true);
    // On the stored look: on its entry for the screen, or a new entry (the server dropped the
    // one that changed nothing without its Theme row).
    const stored = { id: "k1", name: "Worship", screens: [{ screen: "v1", templateOverride: row("th-here"), mask: "m1" }, { screen: "v2", layers: { slide: false } }] } as unknown as Look;
    expect(withLater(stored, split.later.k1!).screens).toEqual(looks[0]!.screens);
  });

  it("follows a Theme row's theme to its new ID by name", () => {
    const row = (theme: string, name = "Lower Third") => ({ theme: { id: theme, name }, slide: "ts-1" });
    const later = { k1: { themes: [{ screen: "v2", templateOverride: row("th-pkg") }] } };
    // The package merged the theme into the collection's "lower third" (its ID there).
    const merged = [{ id: "th-coll", name: "lower third ", slides: [{ id: "ts-1" }] }];
    expect(themeFor(merged, row("th-pkg"))?.id).toBe("th-coll");
    expect(laterArrived(later, { layouts: [], themes: merged })).toBe(true);
    // Same name but without the template slide: not ready, not taken.
    expect(laterArrived(later, { layouts: [], themes: [{ id: "th-coll", name: "Lower Third", slides: [] }] })).toBe(false);
    // Its own ID wins over a name.
    const both = [...merged, { id: "th-pkg", name: "Other", slides: [{ id: "ts-1" }] }];
    expect(themeFor(both, row("th-pkg"))?.id).toBe("th-pkg");
    const stored = { id: "k1", name: "Worship", screens: [{ screen: "v2", mask: "m1" }] } as unknown as Look;
    expect(withLater(stored, later.k1, merged).screens).toEqual([{ screen: "v2", mask: "m1", templateOverride: row("th-coll") }]);
    // Not on the server at all: kept as it was (the server notes it).
    expect(withLater(stored, later.k1, []).screens).toEqual([{ screen: "v2", mask: "m1", templateOverride: row("th-pkg") }]);
  });

  it("sends a Theme row found by name with the server's theme ID (re-import)", () => {
    // Review 4: the first import merged the package's theme into the collection's theme of
    // that name; importing the looks again finds it by name and must send its ID there.
    const row = (theme: string) => ({ theme: { id: theme, name: "Lower Third" }, slide: "ts-1" });
    const looks = [{ id: "k1", name: "Worship", screens: [{ screen: "v1", templateOverride: row("th-pkg"), mask: "m1" }] }] as unknown as Look[];
    const have = { layouts: [], themes: [{ id: "th-coll", name: "Lower Third", slides: [{ id: "ts-1" }] }] };
    const split = splitLater(looks, have);
    expect(split.later).toEqual({});
    expect(split.looks[0]!.screens).toEqual([{ screen: "v1", templateOverride: row("th-coll"), mask: "m1" }]);
    // Found by its own ID: the look goes as it is.
    expect(splitLater(looks, { layouts: [], themes: [{ id: "th-pkg", slides: [{ id: "ts-1" }] }] }).looks[0]).toBe(looks[0]);
  });

  it("follows the looks' new IDs and reports them", () => {
    const looks: LooksImported = {
      added: 1,
      replaced: 1,
      same: 0,
      kept: 0,
      keptBoth: 1,
      skipped: [{ kind: "look", id: "k9", name: "Broken", reason: "choose an existing screen" }],
      notes: ["Look “Lyrics”, screen “Front”: the Theme row was left empty"],
      remapped: [{ from: "k1", to: "x1" }],
    };
    expect(remapOf(looks)).toEqual({ k1: "x1" });
    expect(remapOf(null)).toEqual({});
    const v = importReport(null, [], null, looks);
    expect(v.counts).toEqual([]);
    expect(v.looks?.map((c) => [c.label, c.n])).toEqual([
      ["Added", 2],
      ["Replaced", 1],
      ["Skipped", 1],
    ]);
    expect(v.skipped).toEqual([{ name: "Broken", reason: "choose an existing screen" }]);
    const text = reportText(v, { library: "Made-up Church", folder: "/tmp/ProPresenter", target: "Hall ▸ Songs", looksTo: "Hall", at: new Date("2026-12-01T20:00:00Z") });
    expect(text).not.toContain("- Into:");
    expect(text).toContain("- Looks and masks onto: Hall");
    expect(text).toContain("## Looks and masks\n\n- Added: 2");
    expect(text).toContain("## Changed in the looks on the way in (1)");
  });

  it("binds the audio inputs' ProPresenter devices only on an exact name, and says which need one", () => {
    const dev = (input: string, name: string): AudioInputBinding => ({ schemaVersion: 1, input, source: { type: "device", name } });
    const library: AudioInputBinding[] = [
      dev("a1", "USB Audio Interface"),
      dev("a2", "hw:CARD=Desk,DEV=0 "),
      dev("a3", "usb audio interface"),
      dev("a4", "Made-up Stage Box"),
      { schemaVersion: 1, input: "a5", source: { type: "idn", sourceName: "MADE-UP (Band)" } },
    ];
    const devices = [
      { name: "default", description: "System default" },
      { name: "hw:CARD=USB,DEV=0", description: "USB Audio Interface", channels: 2 },
      { name: "hw:CARD=Desk,DEV=0", description: "Mixing desk" },
    ];
    // By description (bound under the device's name), by name; not another case, not a
    // device it hasn't, not a network source.
    expect(devicesHere(library, devices)).toEqual([dev("a1", "hw:CARD=USB,DEV=0"), dev("a2", "hw:CARD=Desk,DEV=0")]);
    expect(devicesHere(library, [])).toEqual([]);
    expect(noDeviceLine(0)).toBeNull();
    expect(noDeviceLine(1)).toBe("1 audio input needs a sound device: Settings ▸ Audio");
    expect(noDeviceLine(3)).toBe("3 audio inputs need a sound device: Settings ▸ Audio");
    expect(inputDevicesText(0, 0, "Hall")).toBeNull();
    expect(inputDevicesText(3, 1, "Hall")).toBe("Audio inputs: 1 with its sound device on Hall, 2 without (pick one in Settings ▸ Audio)");
    expect(inputDevicesText(2, 2, "Hall")).toBe("Audio inputs: 2 with their sound device on Hall");
    expect(inputDevicesText(2, 0, "Hall")).toContain("Hall has none of their sound devices");

    // What goes to the server, in words.
    const secs: PpPickSection[] = [
      { key: "looks", label: "Looks", config: true, server: true, items: [{ kind: "look", id: "k1", name: "Lyrics" }] },
      { key: "masks", label: "Masks", config: true, server: true, items: [{ kind: "mask", id: "m1", name: "Logo" }] },
      { key: "audioInputs", label: "Audio inputs", config: true, server: true, items: [{ kind: "audioInput", id: "a1", name: "Pulpit Mic" }] },
    ];
    expect(serverWhat(new Set(["a1"]), secs)).toBe("Audio inputs");
    expect(serverWhat(new Set(["k1", "a1"]), secs)).toBe("Looks and audio inputs");
    expect(serverWhat(new Set(["k1", "m1", "a1"]), secs)).toBe("Looks, masks and audio inputs");
    expect(serverWhat(new Set(), secs)).toBe("Looks and masks");
    expect(serverIds(new Set(["a1", "p1"]), secs)).toEqual(["a1"]);

    // The report: the line first, the names listed.
    const looks: LooksImported = { added: 3, replaced: 0, same: 0, kept: 0, keptBoth: 0, skipped: [], noDevice: ["Band Feed", "Choir Mics"] };
    const v = importReport(null, [], null, looks);
    expect(v.noDevice).toEqual(["Band Feed", "Choir Mics"]);
    expect(importReport(null, [], null, null).noDevice).toEqual([]);
    const text = reportText(v, { library: "Made-up Church", folder: "/tmp/ProPresenter", target: "Hall ▸ Songs", looksTo: "Hall", what: "Audio inputs", at: new Date("2026-12-01T20:00:00Z") });
    expect(text).toContain("- Audio inputs onto: Hall");
    expect(text).toContain("**2 audio inputs need a sound device: Settings ▸ Audio**");
    expect(text).toContain("## Audio inputs without a sound device (2)\n\n- Band Feed\n- Choir Mics");
  });
});
