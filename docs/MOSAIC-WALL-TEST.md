# Video walls on Vesper Mosaic Display: the owner's hardware test

Lane D5 (`docs/MOSAIC-DISPLAY-PLAN.md` §4, §11) built video walls on Vesper Mosaic Display
boxes. The tile maths, the flip timing decision, the sync settings and the server's wall
settings are tested automatically. What needs real displays is whether the tiles look like
one picture and stay in step. Plan about 30 minutes.

## What you need

- **Two display boxes** (x86-64 mini PCs, Ubuntu LTS, Vesper Mosaic Display 0.2.x with D5,
  no desktop on the display card), each joined to the site (Vesper Site Manager ▸ Devices shows both
  online), on a **wired** network. Wi-Fi is a known risk.
- **Three identical displays**, all set to the **same refresh rate** (60 Hz): two on box A
  (for "one box"), one on box B.
- **A test source on the site** that moves and shows time: Vesper's own output of a
  presentation with a running clock, a stopwatch video, or a moving vertical line. A
  sharp vertical line moving left and right shows tearing between tiles best.
- A phone that films at 120 or 240 fps (slow motion) for the in-step check.

## 1. One box, two screens (box A)

1. Oriel ▸ Screens ▸ Displays ▸ Video walls ▸ New wall: name `Test A`, 1 row × 2 columns,
   bezels and visible screen size as measured (mm), Shows: the test source. Put box A's two
   screens in R1 C1 and R1 C2, then Save.
2. **Look for:** one picture across both screens. The bezel strips are left out, so a
   diagonal or circle crossing the gap stays straight. Try Fit, Fill and Stretch (the
   screen settings of each screen; set the same on both):
   - Fill: the wall covered, the top and bottom of a 16:9 picture cut off;
   - Fit: the whole picture in the middle of the wall, black on the outer halves;
   - Stretch: the whole picture, stretched wide.
3. **Look for:** the moving line never "breaks" at the gap (both screens flip together:
   they share a KMS flip pair). Film it in slow motion: both halves change in the same
   frame.
4. Identify the wall: each screen shows its row and column.

## 2. Linked boxes (A and B)

1. Delete `Test A`. Make `Test B`: 1 × 2, box A's screen 1 in R1 C1, box B's screen in R1 C2,
   the same source.
2. Wait 10 seconds (the sync group agrees its delay), then check the wall card in Oriel:
   - the wall's status reads **In step · N ms** (N is the shared delay: typically 30–60 ms
     at 60 Hz);
   - under the picture, one line per screen: `auto · N ms · 0 late`. `auto` is the delay
     mode (the group finds the smallest delay every screen keeps); the delay should be the
     same, or within a millisecond or two, on both lines; `late` counts pictures dropped to
     stay in step since the screen started (`(n lately)`: in the last few seconds).
3. **Look for:** film both screens in slow motion. The moving line should change on both
   within one refresh of each other (at 240 fps, at most 4 slow-motion frames apart).
   Up to half a refresh apart is expected: the two boxes' refreshes aren't locked
   (genlock is out of scope).
4. **Stress it:** start a large file copy over the same switch, or unplug box B's network
   for 3 seconds and plug it back. Expected: `late` goes up for a moment, the card shows
   "out of step" in amber and a "late pictures" note, then **In step** again within about
   ten seconds, without touching anything.

## Reading the figures

| What you see | What it means | What to do |
|---|---|---|
| `auto · 42 ms · 0 late`, both lines alike | In step | Nothing |
| `… · n late (k lately)` keeps rising on one screen | That box can't show pictures in time (slow decode or render, a busy network) | Check that box's Diagnostics; try a wired port; a lower resolution source |
| `No frame sync` | The screen shows the source but not in the sync group (an older box, or its tile didn't arrive) | Update the box; check "update this box" on its card |
| `… · in wall:Other` | The tile is in another wall's group | Edit the walls so each screen is in one wall |
| The delays differ by more than a frame | The boxes disagree on the group's delay (an old IDN library on one) | Update both boxes to the same Vesper Mosaic Display version |
| In step, but the screens visibly differ | The site clock isn't shared (a box's IDN Node not in the site) or the displays add different latency (a TV's picture processing) | Check Vesper Site Manager ▸ Devices; set both displays to "game" / "PC" mode |

## Please report

Box model and GPU, display model, the source, what you saw in each step (a phone video if
something looks wrong), and the sync lines from the wall card.
