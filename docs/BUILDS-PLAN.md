# Object builds (G18)

Batch 9, lane R. Design note for gap G18 of [ORIEL-REDESIGN-PLAN](ORIEL-REDESIGN-PLAN.md)
(section 4.3, the slide editor's Build tab: "Build order", one row per object with its
trigger and effect). Builds reuse lane T's transitions ([TRANSITIONS-PLAN](TRANSITIONS-PLAN.md)).
Status at the end.

## 1. Model

`Slide.builds: Build[]` (`crates/model/src/build.rs`, omitted when empty): the slide's build
**order**, one entry per build of an element, in the order they play.

| Field | |
|---|---|
| `element` | the element it moves (`ElementId`) |
| `paragraph` | optional: one paragraph of the element's text (index from 0): a per-paragraph build (section 1.1) |
| `mode` | `in` (hidden until it builds in) or `out` (shown until it builds out) |
| `start` | `onNext` (default), `withPrevious`, `afterPrevious`, `withSlide` |
| `delay` | seconds after its start point (default 0) |
| `transition` | the shared `model::Transition`: kind, duration, easing |

An element can have one `in` and one `out` build. A build that names an element the slide no
longer has is ignored (an undone element delete brings it back); `setSlide` keeps such builds (the
editor sends them back with the order, and undo restores them), at most 1000 builds a slide.

**Steps.** The order splits into steps: step 0 is every `withSlide` build plus the
`withPrevious` / `afterPrevious` builds before the first `onNext`; each `onNext` build opens the
next step, and the `withPrevious` / `afterPrevious` builds after it join that step. Within a
step, an `onNext` / `withSlide` build starts at the step's start plus its delay, a
`withPrevious` one at the previous build's start plus its delay, an `afterPrevious` one at the
previous build's end plus its delay.

**What an element shows** (`model::build::frame(slide, step, t0, t)`, pure, unit tested): with
`step` onNext steps taken, every build of a step before the current one is finished, the
current step's builds are at their own progress, later ones not started. An `in` build not
started hides its element, an `out` build finished hides it. In motion:

- `dissolve` (and cut, fade through colour, vendor kinds): the element's opacity;
- `push` / `slide`: the element moves in from beyond the canvas edge (in the direction of
  motion) to its place, or out the same way, at full opacity;
- `zoom`: the element fades and scales about its centre (bounds scaled, text with it is
  laid out again; `in` grows from 0, `out` shrinks from 2×);
- `wipe`: plays as a dissolve in this version (an element clip is future work).

### 1.1 Per-paragraph builds (`childBuilds`)

A build with `paragraph` builds one paragraph of a text element instead of the whole element,
with the same start modes, delays and steps as element builds (a text's lines build one by one,
each on Next, or after the previous). It fades the paragraph in place: every transition kind
plays as a dissolve, and the paragraph keeps its room in the layout (nothing reflows). A build
of a paragraph the text no longer has, or of an element without text, is skipped like a build
of a missing element. `frame` sets the transient `TextBox::paragraph_opacity` (never stored or
sent); the renderer fades that paragraph's glyphs, their outline (and so the text shadow made
from them), underlines, highlights and line-mask boxes (`render::text` `SpanInfo::ink`,
`raster`).

## 2. Engine (Next steps through builds)

`ShowState.build: Option<BuildState { layer, slide, step, steps, at }>` follows the slide
that went live (`go`): `step` 0, `steps` its number of onNext steps. `next` takes the next
build step while one remains (no layer change: the layer keeps its picture and only the
elements move); `prev` takes one back, **replaying the step it leaves in reverse**
(`model::build::moving_frame` with `back`: the step's timing mirrored, so an in-build leaves the
way it came, an out-build comes back, and the build that finished last goes first; a step with
nothing that moves, all cuts, cuts back at once). Past the
last step, `next` goes to the next slide as before; at step 0 `prev` goes to the previous
slide. Look-ahead (`cursor`, prefetch) ignores builds. Triggering a slide (by click, hotkey,
playlist) starts it at step 0.

Render: the screen plan carries the build step and its start; the render thread's slide
content keeps them (a new step updates the track's content in place, no layer transition) and
draws `frame(...)` at each frame's time. A screen renders every tick while a build moves, and
once more when it settles; the drawn slide's content hash is the picture fingerprint. Nothing
changes in `crates/render`: a build frame is an ordinary slide.

**Stage.** The current-slide picture shows the live slide at its build step (settled); the
next-slide picture is the next *slide* (as it looks when triggered: step 0 settled).
Thumbnails, `/render` and the editor show every element (as authored).

## 3. API and Oriel

- `Slide.builds` is part of the slide document (Codex collections, change log, bindings);
  `setSlide` gains `builds` (the whole list). README updated.
- The show state gains `build: {layer, slide, step, steps} | null`.
- Oriel: the editor's **Build** tab lists the slide's builds in order (element, In/Out,
  trigger, effect with direction, duration, delay), move up/down, remove, "Add build" for the
  selected element, and a Preview that plays the slide's builds in the editor canvas (client
  side, dissolve and move). The Show page shows "Build 2 / 3" on the live slide's tile and in
  the preview header.

## 4. Imports

`pro-import` maps each element's `buildIn` / `buildOut` (start, delay, transition through
the shared transition mapping) and orders them by the slide's `elementBuildOrder` (builds it
does not list follow in element order). A text element's `childBuilds` become per-paragraph
builds in (`index` → `paragraph`, start and delay mapped; a child build has no transition of
its own, so it takes the element's build-in effect, else a cut), ordered by their UUIDs in the
same `elementBuildOrder`; the element's own build-in stays as it is. `childBuilds` of an
element without text, and the text reveal, stay in `import.unmapped`.

## 5. Other items of this lane

- Video element sound: see TRANSITIONS-PLAN, "Video element sound".
- Masks on stage screens and the transparent keyhole: see LOOKS-MASKS-PLAN, "Stage masks and
  the transparent keyhole".

## 6. Owner questions (answered with a recommendation)

- *Does Previous replay a build backwards?* Yes (owner, 2026-11-28): Previous replays the step
  it leaves in reverse, timing mirrored; a step of cuts cuts back.
- *Stage "next" during builds?* The next slide, not the next build step: the performers see
  what comes after this slide.

## 7. Status

| Stage | | State |
|---|---|---|
| 0 | This plan | done |
| 1 | Builds: model (`crates/model/src/build.rs`), engine stepping (`show.rs` `BuildState`, `next` / `prev`), drawing (`engine.rs`: the track's slide content follows the step, `model::build::frame` per frame), stage pictures, import, `setSlide {builds}`, `state.build`; tests (model unit tests, an import test, the server test `builds::`); Oriel Build tab (`InspBuild.svelte`, `builds.ts`), step preview in the canvas, "Build n/m" on the Show page's live tile; stub, vitest, shots | done |

| 2 | Sound for video elements | **not built**: planned in TRANSITIONS-PLAN, "Video element sound" (move element players to the actor's registry with a synced clock and a slide-group audio source; `FillKind::Media.audio`; a mute and level in the Shape tab) |
| 3 | Masks on stage screens (`Screen.mask`) and the transparent keyhole | done: LOOKS-MASKS-PLAN section 9 (render and server tests; no Oriel picker yet) |
| 4 | Previous replays a step's builds in reverse (`BuildState::back`, `model::build::moving_frame` / `move_length` / `move_marks`; engine, element sound and the screens follow it); model unit test, server test `builds::next_steps_through_builds_then_slides` (green dissolves out on Previous) | done |
| 5 | Per-paragraph builds (`Build::paragraph`, `TextBox::paragraph_opacity`, the renderer's paragraph ink), `childBuilds` import, Oriel Build tab: "By paragraph" and a whole-object / paragraph choice per row; model and importer unit tests, vitest, shot `edit-builds-paragraphs` | done |

Touched outside the new files (stage 1): `engine.rs` (`Content::Slide::build`, `Side::Slide`'s built
frame, `Track::building`, same-key updates keep the build), `show.rs` (`ShowState::build`,
`live_build`, `build_step`, `ScreenPlan::builds`), `stage.rs` (`picture_source`); nothing in
`crates/render`.

Not done (later): per-paragraph builds play every effect as a dissolve (no per-paragraph
motion) and the editor's step preview shows a text built by paragraph whole; the importer's
reading of `childBuilds` (paragraph index, the element's build-in effect) is inferred from the
schema, not checked against files from the source program; a wipe clip per element (plays as a dissolve);
builds on props, messages and theme-override renders (they show every element); the editor's
Preview plays the motion (it shows each step settled).
