# Content on sets: two-machine test

A checklist a person runs on two real machines, each the Codex box of its own site (two
campuses), for what the server's tests can't prove on one box: two libraries really syncing
through a shared place, campuses away and back, and files really missing on one side. How
content on sets works: `docs/CODEX-PLAN.md` ("Content on the library's sets") and the protocol
README ("Content on the library's sets").

Use synthetic content only: names like "Example Song", "Test Theme", "Sunday Example",
pictures and videos you made for the test. Never a church's real library.

## Setup

- **Campus A** and **Campus B**: two Vesper servers of the same version, each with its own
  Codex, an Oriel connected to each. Both reach one shared folder (a share mounted at the same
  or a different path on each).
- On both: Settings ▸ Campuses: sync on, the shared folder as the place, a different campus
  name each ("Campus A", "Campus B"), size limit 1024 MB.
- On A: a collection "Test Collection" with two shelves, three presentations (one using a
  picture, one a video), a theme, two playlists in a playlist folder, a manual bin with three
  items (one with a display name and a trigger setting changed).
- Watch each server's log (`journalctl -u vesper -f` or the Windows log) during every step:
  a step fails on any `ERROR` or a repeating `WARN`.

Each step: **Do** what it says, then **See** what must be seen. Wait up to a minute for a
change to cross (the publish pass runs within seconds, the library's sync on its own schedule).

## Sharing and the first copy

1. **Do:** On A, share "Test Collection" as `publish`, its playlists as `publish`; on B, take
   the collection A lists under "From other campuses" into a new collection.
   **See:** B shows the shelves, presentations (names, slides), the theme, the bin with its
   three items, but no playlists yet. B's log has no "needs a choice".
2. **Do:** On B, set the playlists' switch of that collection to `take`.
   **See:** B shows the playlist folder and both playlists with their items in A's order.
3. **Do:** Restart B's server, then A's.
   **See:** Neither log shows a publish of any document after the start (a second start writes
   nothing); `codex/content-sets.json` on each has the same `docs` as before the restart.

## Edits both ways

4. **Do:** On A, rename a presentation and change a slide's text.
   **See:** B shows the new name and text; A's log shows no read-back of that document (it is
   not published straight back).
5. **Do:** Set both collections to `both` (playlists too). On B, edit the theme's font size and
   reorder a playlist's items.
   **See:** A shows both changes; the theme's presentations on A follow the theme.
6. **Do:** On B, move a presentation to the other shelf; on A, add a presentation to a shelf.
   **See:** A shows the move; B shows the new presentation on that shelf. Neither side changes
   the order its own operator sorted the shelf by.

## Choices

7. **Do:** Unplug B's network (or stop its server). Edit the same presentation on A ("A's
   version") and on B ("B's version"). Reconnect B.
   **See:** On both, Oriel offers a choice for that presentation ("Changed at two campuses"),
   both sides named with when they changed (the other side's time is when the other campus
   made its edit, not when it arrived) and their slide counts.
8. **Do:** On A, choose "Load their copy".
   **See:** A shows "B's version"; the choice is gone on both. Oriel offers Undo.
9. **Do:** On A, Undo.
   **See:** A shows "A's version" again (exactly that version, from the history), and B shows
   it too after the next sync.
10. **Do:** Repeat step 7 with the theme and with a shelf's name; on B choose "Keep mine".
    **See:** Both campuses end with B's versions. On A, the history of the theme and of the
    shelf lists the version that was replaced, and Restore gives it back.
11. **Do:** Import the same synthetic Vesper package into a new collection on each campus (the
    same presentation ids), then edit one presentation differently on each. Share A's as
    `publish` and attach it on B to B's collection from that package.
    **See:** The presentation waits for a choice "at both campuses"; choosing settles it on
    both, and no second copy of the presentation remains.
11a. **Do:** Repeat step 11 with another presentation, and choose on A and on B within the
    same few seconds (A "Keep mine", B "Load their copy").
    **See:** The presentation is on both campuses (in neither trash), in one entry (the same
    on both: the lower entry id); if both choices crossed, it may wait for one more choice.

## Deletes and their scopes

12. **Do:** On A, delete a presentation "only here".
    **See:** It is in A's trash; B still has it. A's next pass doesn't bring it back from the
    set.
12a. **Do:** On A, Undo that delete (or restore it from the trash), then edit it on A.
    **See:** The edit reaches B, and nothing waits for a choice on B (A took its old entry
    again, IDN's `rejoin`; no second entry for the presentation in the set).
13. **Do:** On A, delete another presentation "everywhere".
    **See:** It is in A's trash and, within a minute, in B's trash ("deleted at Campus A").
14. **Do:** On B, put a presentation live. On A, delete it "everywhere".
    **See:** B keeps it while it is live (log says why), then puts it into the trash once it
    is no longer live.
15. **Do:** On B, turn off "Accept deletes made everywhere at other campuses". On A, delete a
    playlist "everywhere".
    **See:** B keeps the playlist; A's delete stands at A. Turn the setting back on.
16. **Do:** On A, delete a playlist folder with "move its playlists up a level", then Undo.
    **See:** The folder is back with its playlists in their places on A, and on B after the
    sync (the playlists never vanished on B).
17. **Do:** On A, delete a bin with "move its items into" another bin, then Undo.
    **See:** The bin is back with its items on both; the other bin no longer holds them on
    either campus.
18. **Do:** On B, delete a bin folder "everywhere" with its bins into the trash.
    **See:** The bins are in A's trash too; their sets are not made again by A's next pass.

## Bins

19. **Do:** On A, change a bin item's display name, turn another off, change a trigger setting.
    **See:** B's bin shows the same name, switch and trigger setting, on the right items.
20. **Do:** On both, put the same picture twice in a bin while B is away; reconnect.
    **See:** Both bins agree on their items; no item is lost.
20a. **Do:** On A, take a picture out of a synced bin "only here".
    **See:** A's bin no longer has it, B's still does, and A's bin doesn't get it back after
    a few minutes. Add it on A again: both bins agree.
20b. **Do:** On A, take another picture out of the bin "everywhere".
    **See:** Within a minute it is gone from B's bin too (the picture stays in both libraries).

## Documents' media

21. **Do:** On A, add a new picture (bytes B doesn't have) to a presentation that is in no
    playlist or bin of B. On B, the collection's "keep ready" is on.
    **See:** B opens the presentation with that picture missing ("not on this box yet"); B's
    library lists the item as not local, and it stays not local (no playlist or bin uses it).
22. **Do:** On B, "Fetch now" for that presentation's media.
    **See:** The picture is copied to B and shows.
23. **Do:** On A, add that presentation to a playlist both share.
    **See:** With keep ready on, B fetches the playlist's media by itself; with keep ready off
    for the collection on B, it doesn't until "Fetch now".
24. **Do:** On B, keep the library "only what is pinned or used" (on demand) and restart B.
    **See:** Every content file (presentations, themes, playlists) is still on B's disk; media
    not pinned or used may be let go when B's disk needs room.
25. **Do:** Put the same video file (same bytes) into B's library by hand before A uses it in a
    presentation; then on A add it to a presentation.
    **See:** B's presentation plays B's own copy (no second copy fetched). Then edit that
    presentation on B: A's "Document media" set still names A's item for those bytes (B adds
    no item of its own; check A's library has one item with that SHA-256 in that set).
26. **Do:** On A, remove the picture from every presentation that used it.
    **See:** The item leaves the collection's "Document media" set on both (taken out for
    every campus); the file stays in the libraries (Vesper never deletes media). A picture a
    presentation on B still names is put back into the set by B within a minute.

## Playlists' media (playlists shared alone)

26a. **Do:** On both campuses set the joined collection to "not shared" and its playlists to
    "both" (B keeps the library on demand, the collection kept ready). Wait a minute.
    **See:** Both campuses list one "<collection> · Playlists" set (the earliest linked: the one made first, else the lower id) with a
    "Playlist media" set under it; the collection's own set is no longer synced. After a
    minute or two each campus's library holds only that one playlists' set for the collection
    (the other campus's own is gone where it was made; the other campus may have taken it
    for a moment, read-only, until then), and
    the sync status shows nothing left to send.
26a2. **Do:** On B, give its other (own, never joined) collection the same name as the joined
    one and set its playlists to "both" as well.
    **See:** A takes B's other collection's playlists' set for a moment at most (read-only,
    to read its marker) and then lets it go for good; it never lists it as the joined
    collection's, and that collection's playlists don't mix with the joined one's on either
    campus.
26a3. **Do:** Join a new collection from A on B, and at once (within a few seconds, before
    any pass) set it to "not shared" with its playlists "both" on both campuses. Add a
    playlist on A.
    **See:** Within a few minutes both campuses sync the same one playlists' set for it, and
    A's playlist shows on B.
26b. **Do:** On A, upload a new picture and a new sound, and put both in a playlist (and a
    third picture in a media playlist).
    **See:** Both playlists arrive on B; the picture and sound show "not on this box yet" until
    they are copied, then play on B. In the library's own tools, A's "Playlist media" set holds
    the three items, and B's lists the same items under the same ids.
26c. **Do:** Before A uses it, put a file into B's library by hand; then on A upload the same
    file (same bytes) and add it to a playlist.
    **See:** B's playlist plays B's own copy. B's "Playlist media" set names A's item for
    those bytes, not B's; B's library lists A's item as not local, and it stays not local.
26d. **Do:** On A, add a presentation made after step 26a (with a picture background and a
    theme of its own) to the playlist.
    **See:** The playlist reaches B naming B's own copy of it: a new presentation in a shelf
    "From <A's campus name>" in the joined collection, with the picture and the theme (a copy
    of A's theme, once). B can run the service.
26d2. **Do:** On A, make a second playlist with the same presentation; then edit the
    presentation on A.
    **See:** B's second playlist uses the same copy (no second one). The edit stays on A: B's
    copy keeps its words, and A's playlists still name A's presentation.
26d3. **Do:** On B, delete the copy.
    **See:** It isn't made again; B's playlist shows that item as missing. Restoring it from
    B's trash brings it back into the playlist.
26e. **Do:** On A, take the picture out of the playlist.
    **See:** Within a minute the picture leaves the "Playlist media" set on both campuses; the
    file stays in both libraries.
26f. **Do:** On A, set the playlists back to "not shared".
    **See:** Nothing is deleted on either campus; new playlists and media made on A no longer
    reach B.
26g0. **Do:** With the whole collection and its playlists shared, add a presentation to a
    playlist on A.
    **See:** B's playlist names the same presentation (the same document at both): no copy,
    no "From …" shelf.
26g. **Do:** With the whole collection and its playlists shared, use one picture in a
    presentation and in a playlist on A.
    **See:** B has one item for it (the same id as A's), in both "Document media" and
    "Playlist media", copied once.

## Bigger and odd cases

27. **Do:** On A, make a presentation with many slides and pictures so its content file is
    several MB (import a synthetic deck of 300 slides).
    **See:** It reaches B whole (slide count, pictures named), and an edit of one slide on B
    comes back to A.
28. **Do:** After step 11 (two collections that each had their own part sets were joined),
    open the joined collection's top-level set in the library's own tools on both campuses.
    **See:** One Presentations and one Themes part set remain (the lower id each); the other
    campus's content is in them; neither campus lost a presentation.
29. **Do:** With B on a newer Vesper than A (if one is at hand), edit a presentation on B.
    **See:** A holds it unread ("update this server") and doesn't overwrite it. Update A to the
    newer Vesper: A reads it at its next pass, and later edits from B arrive.
30. **Do:** Stop A's server for a long while (a day or more of B's edits), delete a
    presentation on B "only here" meanwhile, start A.
    **See:** A keeps the presentation (a delete only at B), and nothing else changes.
31. **Do:** Stop A's server long enough for its set events to be lost (or the first start
    after a restore of A's data), and meanwhile delete a presentation on B "everywhere".
    Start A.
    **See:** The presentation is in A's trash ("deleted at Campus B"). A presentation whose
    entry was removed by hand at A in the library's own tools is published again (in the same
    entry, taken again), never put into the trash.

## Done

Every step's **See** held, and neither log shows an `ERROR`. Note any step that didn't, with
the time, both campuses' logs around it, and both `codex/content-sets.json` files.
