# Vesper Codex: implementation plan

Step 3 of the server-first build plan, after IDN media/audio (step 1) and the Site Manager (step 2).
The Oriel redesign follows, and its Library page builds on Codex. This document is the working
plan; PRODUCTS.md and ARCHITECTURE.md describe the product, and the protocol README's Codex
section describes the API as built.

**Status (2026-11-28):** M0–M15 are done (M13, the encrypted export and import, last), and
since then per-document version history and Vesper packages (collection export files and
playlist packages; see [What's left](#whats-left)).

## Decisions (owner, 2026-12-14/15): the Codex on IDN's Beta65 library

- **Collections stay Vesper's** (documents and rights).
- **Manual media bins on library sets** owned by holder `vesper-codex` (`vesper_codex::bin_sets`):
  a collection is one top-level set, bin folders and bins nested sets (audio bins under a set
  "Audio"), a bin's set its library items in the bin's order. Kept both ways: bin edits write the
  sets after every write of the Codex; a set changed by someone else (an administrator in the
  library's tools, a synced campus) is read back into the bin on `set_changed`. A set holds item
  ids only, each once, so a bin item's own trigger settings, display name and enabled switch, a
  media used twice and media that aren't library items stay in the bin document, which stays the
  bin's record for the bin API (unchanged). One-time conversion at the Codex's load, recorded
  step by step in `codex/bin-sets.json` (safe to run again after a crash); the bin documents
  stay. Smart bins stay documents. Show boxes read bins as documents (IDN's cache has no sets);
  sync between Codexes carries bins as documents and each Codex keeps its own sets. Limits:
  10,000 sets, 16 levels, 50,000 items per set (bin edits past them refused plainly).
- **Per-file settings travel with the file** as the Codex's data on the library item
  (`vesper_codex::item_data`, IDN `item_data`, kept under 2 KB).
- Items' `state` (local / not local; on show boxes the cache's) and `rev` reach clients; a change
  of an item's data sent with an older `rev` is a `409` with both versions (`LibraryConflict`).
- **Duplicates are merged only when a person asks** (`vesper_codex::duplicates`, IDN `duplicates`
  and `merge`): Oriel's Duplicates screen (from the media browser) lists the copies, the library's
  suggested keeper pre-selected with why (Vesper asks it to prefer the copy Vesper's media use,
  `prefer_holder: "vesper-codex"`); the person may keep another. Merging is the site's admins'
  (audited `codex.mergeMedia`), like the Codex's other library-wide removals; the library merges
  as the Codex's program acting as an operator. A merged id answers as the kept item: assets on it
  keep playing with no write. A copy on a read-only share, or held by another program, is refused
  with the library's reason.
- **A conflict asks the second person** (Oriel): "Load their copy" (nothing of theirs is
  overwritten) or "Overwrite" (sent against the revision seen, so the library keeps what it
  replaced); a quiet "Undo" gives that version back, and a media file's "Previous versions" lists
  them with Restore. "Needs a choice" (an item changed at two places of a synced library) opens
  the same prompt (IDN `choose`). Oriel deletes no library items, so there is no in-use delete
  warning.
- **Sharing between campuses, per collection** (`vesper_codex::campuses`, owner GO 2026-12-15):
  Settings ▸ Campuses (`GET/PUT /codex/library/sharing`, saved by admins) names a shared place and, per
  collection, not shared / publish / take / both; the Codex box applies it at every start and
  every 15 s with the library host's own calls (IDN Beta68: `LibraryServer::set_sync_place`,
  `sync_options`, `sync_status`, `sync_set`, `sync_in_place`, `pins`, `fetch_here`, `choose`,
  `item_state`). The collection's top-level set is what syncs.
  The place is a **folder** (`SharedPlace::Folder`, a path on the Codex box: a mounted share or a
  synced folder); the enum can take a cloud place later (IDN's `idn_cloud::SyncPlace`). How a campus's sets reach Vesper here: a shared collection's
  sets made elsewhere (bins, bin folders) are adopted as the collection's bins on the next bins
  pass (`bin_sets::adopt`, the same ids; leaf sets are bins, sets with children folders); set
  changes are read back into bins as before; a bin deleted at another campus stays here as a
  document (never remade). A top-level set another campus shares that no collection here holds is
  listed "From other campuses"; an admin takes it into a new collection or an existing one
  (`POST /codex/library/sharing/attach`, which replaces that collection's own top set), never
  silently. Changes made at both campuses while one was away are both kept and "need a choice".
- **Keep every file here** (default) or **keep only what is pinned or used** (IDN on-demand), per
  Codex box. Pins by holder `vesper-codex`: on the Codex box and on show boxes (cache pins), what a
  collection's playlists, their presentations and its manual bins use, for collections marked
  "keep ready on this box" (default on). Nothing is fetched while playing: only pins and "Fetch
  now" fetch, in the background. Readiness (`GET /codex/library/ready?playlist=…`): the Codex box
  answers itself, show boxes from the media report they send with every mirror hello (when
  changed, at least every 5 min); Oriel's playlist mark "3 of 40 not on Lobby box yet" with
  "Fetch now" (`POST /codex/library/fetch`, pushed to show boxes as `vesper.codex.fetch_now`).
  Gaps (still on Beta68): no last-sync time in the sync status; no way to ask the library to let go
  of unpinned files now (it lets go only when the disk needs room).
- **Size limit, fetch on request** (IDN Beta67, owner 2026-12-16): Settings ▸ Campuses ▸ Size limit
  (`syncMaxMb`, per Codex, i.e. per site; default 1024 MB, 0 none; IDN `set_sync_max_mb`, applied
  at every start). A file over this campus's limit is listed but not copied by itself: IDN's
  `too_big`, Vesper's `LibraryItemStatus.tooBig`; Oriel's badge "Fetch on request · 2.30 GB" with
  **Fetch now** (`POST /codex/library/fetch`) and **Pin** (`POST /codex/library/pin`, items pinned
  by hand on the Codex box, `<data>/codex/library-pins.json`, at most 2,000). The Codex box's pins
  (kept-ready items and those pinned by hand) are set whenever a shared place is named, so a
  kept-ready file over the limit is fetched too. Recordings (library kind `recording`) are never
  synced (IDN); they never become a collection's media, and a pin by hand refuses them. Nor are
  files in the library's top-level `Exports/` (IDN Beta68 `local_only`, whatever set holds them;
  checked with two libraries in `campuses::tests`); a pin by hand refuses them too.

## Content on the library's sets (owner, 2026-12-17; as built, stages 1–7)

The richer-sets plan: a collection's presentations, themes, shelves, playlists and playlist
folders also live on IDN's library sets (Beta71; Beta72 and Beta73 since 2026-12-18), so the library's sync carries them between
campuses as it carries bins. Code: `vesper_codex::content_file`, `content_sets`,
`content_publish`, `content_readback`, `content_choices`, `content_deletes` (bins:
`bin_sets`). The REST API and the documents are unchanged; the protocol README's "Content on
the library's sets" says what clients see.

- **What is the truth.** The documents in `collections/<id>/portable/` stay the Codex's working
  copy: every edit is written there first by the one writer. The sets are what travels.
- **Shape.** The collection's top-level set (bins hang under it; the unit a campus shares) holds
  two part sets, Presentations and Themes; its playlists are a top-level set of their own,
  `<collection> · Playlists`, with their own sharing switch (`CollectionSharing.playlists`,
  default not shared; stage 2's Playlists part under the top set is moved there at the next
  pass and retired). A part set carries one marker entry (kind `vesper-part`, data
  `{"part", "v": 1}`), the only way it is found again anywhere. Which playlists' sets belong
  to a collection is told by **playlists links** in its Presentations part and in the
  playlists' set (kind `vesper-link`, `{"playlists", "top", "seen", "v": 1}`, one per campus,
  travelling with the collection's set and with the playlists), never by the name; a campus
  syncs one playlists' set per collection, the earliest linked of its own and the linked ones
  in the place (a link that has seen another gives way; then the lowest id), and the publish
  pass keeps that one even when its own has a lower id, so a set that would lose is never
  sent. A campus switched to playlists only before any link went through still pairs: it
  takes (read-only) the place's sets of its playlists' set's name that another campus wrote
  and reads their marker, which names the collection's top-level set. A
  part set that changes is read back whole. A set is a Codex's own (`made`, the only sets it ever deletes by
  its record) only when its own `set_make` made it. A presentation, theme or
  playlist is an entry whose item is its **content file** (compact deterministic JSON
  `{"assets", "document", "format", "formatVersion"}`, named `<name> (<8 hex of its id>).json`,
  in `<collection folder>/Vesper/<Part>/`); a shelf a set folder of Presentations with a
  `library` entry; a playlist folder a set folder of Playlists. No order is sent or read for
  library content; a playlist's item order is inside its file.
- **Publish pass.** Woken with the bins' pass after every write (and a full check every
  minute): a document whose fingerprint differs from the one last published is unpublished;
  its file is built again, and other bytes change the entry against the recorded revision (the
  entry and its file in one call, a file past IDN's inline limit through the host's
  `set_entry_make_from` / `set_entry_change_from`; the item keeps its id). A change refused as made elsewhere
  marks the document "needs a choice", never overwritten. A deleted document's entry goes with
  its file into the library's trash.
- **Read-back.** After each pass, the set events since last time (IDN `set_changes`) are read:
  an entry changed or added elsewhere is decoded and written into the documents through the
  writer (logged, announced, the version it replaces kept in the history); never over an edit
  here not yet published, never into a document waiting for a choice; a content file of a newer
  Vesper is held unread, read again at every pass and taken once this server reads it (updated,
  or its entry changed since; edited here meanwhile, it waits for a choice); a content file
  over 32 MiB is never read (a problem says so). A document the writer doesn't take stays to be
  read again. A set that can't be listed is listed again at the next pass (after a reset, the
  place in the events doesn't move on). Media a document names that this collection lacks: the item named when
  its file is here, else an item here with the same SHA-256 (no second copy), else the item
  named, not here yet. Order is never read.
- **Choices** (`/codex/content/choices`, `/codex/documents/{kind}/{id}/choose`): changed here
  and elsewhere, kept twice by IDN, or at both campuses with other content when two
  collections were joined. "Theirs" reads the other version in (this one kept in the
  history; the answer's `replaced {kind, id, version}` is its Undo through the history
  restore, for presentations, playlists, themes and libraries); "mine" writes this one over
  (IDN keeps the other as a version of the item). The other side carries when that campus
  made its change (`changedAt`: IDN's `conflict_by.at` for a pair kept twice, else the
  entry's `changed`). The same change made at two campuses is no pair (IDN Beta72). Two
  entries for one document (collections joined): the one with the lower entry id stays, the
  same at both campuses whichever chooses first (both at once never lose it); the choice says
  what it holds, the other entry goes everywhere, and a campus whose record named that one goes
  over to the one that stays, still waiting for its own choice.
- **Deletes and their scopes.** In a synced collection a delete is "only here" (default, IDN
  `deletes: local`) or "everywhere" (that one delete); playlists follow their own set's
  sharing. A delete made everywhere at another campus puts the document (or bin) into this
  campus's trash, not while it is live, unless "Accept deletes made everywhere" is off (then
  IDN refuses them on every synced set); the document is marked before its trash, so a trash
  that fails (or a stop before it) is tried again at every pass. An entry gone while another
  entry for the document is still there (the other of two entries; the part's winning set when
  another campus empties a duplicate part set) moves the document over to it: nothing goes.
  Any other entry gone from a set doesn't delete a document here: the pass publishes it again,
  in that entry taken again (IDN's `rejoin`). After a catch-up reset (the set events lost),
  IDN's `sync_deleted` (what sync deleted here, a delete made everywhere elsewhere) is taken as
  those events would have been; what `sync_left` lists (taken out here only, by hand or by
  Vesper's own "only here") is not. IDN keeps the last 500 `sync_deleted` rows per set: when
  the list is that full, a removal not in it can't be told from one made by hand and waits for
  a person (a "changed elsewhere" choice: "mine" publishes it again, "theirs" puts it into the
  trash). A document deleted "only here" and put back (Undo, a restore from the trash) takes
  its old entry again with IDN's `rejoin` (as the others have it now; changed there meanwhile,
  a choice), never a second entry; IDN lists the entry as taken out from its next sync pass,
  so a quick Undo waits up to 30 s for that. A delete "everywhere" whose document is back
  before the pass took it loses that choice. A shelf's or playlist folder's set folder whose
  delete fails keeps its record (a problem, tried again). Taking a media item out of a bin takes the same scope
  (see `MEDIA-BINS-CODEX-PLAN.md`). A folder's or bin's delete that moved its
  contents (`up`, `move`) keeps what moved where with its trash entry; the restore's `putBack`
  returns what is still there.
- **Bin settings.** Each bin's items' own settings travel as one `bin` entry (`vesper.bin`,
  `<collection folder>/Vesper/Bins`), keyed by library item (see `MEDIA-BINS-CODEX-PLAN.md`).
- **Media of documents.** The library media a published presentation or theme names are
  items of the collection's set of documents' media: one child of its top-level set, named
  "Document media", marker part `media` (never read as a bin or a part), each under the item
  the set already has for those bytes (a campus that matched another campus's media to its own
  copy by SHA-256 keeps naming the set's item, never adds a duplicate). Taken out when no
  published document names them, at every campus once the collection is synced (`set_items`
  with `everywhere`; the item stays): a campus whose documents still name one puts it back at
  its next full look, so the set never only grows at the others.
- **Copies of the presentations a playlist names** (owner, 2026-12-19: "The other campus
  gets its own copy of each presentation when the playlist arrives. It can run the service,
  but later edits at one campus do not reach the other."). The presentations a synced
  playlists' set's playlists name, and their themes, are entries of its "Playlist
  presentations" child set (marker `copies`, pinned by kind; naming the same content items;
  `from` the campus). A campus without a live document of that id makes its own copy (new id,
  shelf "From <campus>", `import.source` `vesperCampus` with `originalId`; themes copied once,
  media by hash) and its playlist names the copy, while what it sends names the original.
  Each original copied once (record: original → copy, campus, SHA-256); never updated; a
  deleted copy not made again (the item names the original again, missing). Module
  `content_copies`.
- **Media of playlists** (owner, 2026-12-19). The library media a published playlist names
  (its media and audio items, a media or audio playlist's included) are items of the
  playlists' media set: one child of the playlists' own set, named "Playlist media", the same
  marker, kept by the same rules as the documents' (under the set's item for those bytes; out
  when no published playlist names them, at every campus once the playlists are synced). It
  is synced with the playlists' set, so a collection whose playlists alone are shared sends
  their media too; turning the playlists' sharing off stops both, nothing is deleted. An item a
  presentation and a playlist both name is in both sets: one item (IDN: an item may be in any
  number of sets and no file is copied; it has the same id at every campus, so a campus that
  has it fetches nothing more; IDN's place keeps a file's bytes per synced set, `SET/f/SHA256`,
  so with both sets synced those bytes may be written to the place once for each). At the
  other campus a playlist's media item resolves as a document's does: A's item when its file is
  there, else an item there with the same SHA-256, which is then used and never fetched for it
  (nothing keeps A's item ready there: an on-demand library leaves it listed, not copied; a
  library that keeps every file copies every synced item, as IDN does for any set), else A's
  item, not here yet until it comes. A read-back document's record keeps the items its file
  names, so that campus never adds its own copy of the same bytes to the set. The presentations
  a playlist names do **not** travel with the playlists: they are on the collection's own set,
  which a playlists-only share doesn't sync.
- **Pins and keep-ready.** The Presentations and Themes part sets are pinned whole on the Codex
  box (holder `vesper-codex-content`) and the playlists' own set by its `playlist` entries
  (IDN's pins by kind: a set pinned whole pins the sets under it, which would pin the
  playlists' media set): content files are small and are the documents, so an on-demand
  library keeps them all. The media sets are **not** pinned: their files follow the
  collection's "keep ready" (pins by item of what its playlists and bins use) and the
  on-demand rules (fetched on request, "Fetch now", the size limit). A separate set is the
  way to keep the two rules apart (and no per-item pins: at most 10,000 per holder).
- **Start and a second start.** A collection's first passes are its conversion: `portable/`
  copied to `collections/<id>/pre-sets/` (kept), every document published, each step recorded in
  `codex/content-sets.json`, `converted` once all are; an entry made just before a crash is
  found again by its id, so nothing is published twice. A second start finds every fingerprint
  published and writes nothing to the sets.
- **Files under `codex/`.** `content-sets.json` (per collection: part sets, the two media sets
  and what they hold, each document's entry, item, revision, fingerprint, choice state;
  what deletes go everywhere), `bin-sets.json` (bins' sets and settings entries),
  `library-sharing.json`, `library-pins.json`, `collections/<id>/pre-sets/`.
- **Two machines.** What one box can't prove is in `docs/CONTENT-SETS-TWO-MACHINE-TEST.md`.

## Decisions (owner, 2026-12-05): several Codexes in one site

These replace "One Codex per site" below.

- **Every Vesper server keeps its own Codex**; a site may have several (a volunteer's laptop
  running Vesper joins the church site and also works standalone at home).
- **No main Codex: each user picks.** Oriel's library shows which Codex it is on and switches
  to any Codex of the site (remembered per Oriel computer). Each box is set to any Codex of the
  site one by one in Site ▸ Devices (`site`: the site server's, as a show box; `own`: its own;
  `other`: another box's own, as a show box of that box; owner, 2026-12-05); a newly joined box
  shows the site server's until set otherwise. A box showing its own serves it to the boxes
  that show it on its own channel in the site (documents, writes, searches, media, pushes);
  the site's server keeps the choices, backups, restores, presence and the site's list. A
  Codex that is away: the boxes showing it keep their last copy and say so.
- **Copies both ways**: Send to (a playlist into another Codex) and Open from (picked items of
  another Codex into this one), with the package import's collision rules only.
- **Access**: site members read and write any Codex of the site, by Vesper's role checks for
  library edits.
- **Optional two-way sync of a chosen collection** between two Codexes (explicit per
  collection, unlinkable; deletions as trash; the newer edit wins a conflict, the other kept in
  history or as a "(conflict)" copy and flagged; offline sides catch up). First version:
  between a box's own Codex and the site server's (owner, 2026-12-05), linked and run from the
  box. Built (2026-12-05): the engine (`codex::sync`: the per-document base both sides last
  agreed on, the plan and its apply through a `SyncSide` per Codex, media assets bringing their
  file in 2 MiB pieces and pointing at the item there, `codex/sync-links.json`, unit tests);
  `codex::sync_run`: the box's side (`Local`: the writer with a forced history version before
  an overwrite, deletes through the REST delete route so they reach the trash, media through
  the library) and the site server's over the link (`Remote`: `vesper.codex.sync_apply` with
  JSON ops, `vesper.codex.sync_media` for the files, answered on the site server only, to site
  members); the routes `GET`/`POST /codex/sync-links`, `DELETE …/{id}`, `POST …/{id}/run`,
  `POST …/{id}/dismiss`; runs at each poll of the site server when either collection moved on
  (its push wakes the poll at once; a box back after being away catches up at its first poll,
  a failed run is retried at every poll); Oriel's sync panel under the Codex switcher (link the
  active collection with one of the site server's, Sync now, the conflicts with Dismiss,
  Unlink). Other pairs (two boxes' own Codexes) would only need the box-served kinds to include
  the sync ones and a remote picked by fingerprint; not offered.

Built (2026-12-05): `codex::site_codexes` (the boxes' choice on the site's server,
`hello`'s `shows`/`own`/`follow`/`followCodex`, the site's Codexes; a box serving its own Codex
on its channel, `Link::serve_on_box`; the mirror's link to the Codex shown beside the one to the
site's server), Open from (`CreatePackage.items`,
`GET /codex/collections/{id}/items`), Oriel's Codex switcher, Open from dialog and Site ▸
Devices' per-box picker. See the protocol README's "Several Codexes".

## Decisions (owner, 2026-11-19/20)

- **One Codex per site**, a module of the Vesper server on the **site's server** (the Site Manager
  box). Other buildings reach it over the church VPN. **No replicas** for now.
- **Naming.** A Codex unit is a **Collection** (per campus, ministry or room). The sidebar shelf of
  presentations stays a **Library**, as in ProPresenter (`model::Library`, `/api/v1/libraries`).
  Wire names: `Collection`, `CollectionId`, `/api/v1/codex/collections`.
- **What a collection holds:** presentations, libraries (shelves), playlists, themes, media assets,
  media bins, media roots, global groups, **plus the documents slide actions refer to**: timers,
  messages, props, macros, clear groups and stage layouts. **Screens, looks, show settings, masks,
  video and audio inputs stay per box**, as does everything in `machine/`.
- **Show boxes cache only what is scheduled:** media used by the box's playlists and bins is
  prefetched; anything else is fetched on demand; the cache has a size cap with LRU eviction of
  media nothing scheduled uses. Live output always plays from local disk, never across the network.
  Media not cached yet when triggered behaves like missing media, with availability `copying`, a
  "still copying" notice and a high-priority fetch.
- **Edits are write-through:** a show box forwards content writes to the Codex; if the Codex can't
  be reached, edits answer `503 unavailable` and the show keeps playing. No offline edit queue.
- **Oriel** sends show-time edits through its show box; Codex management and uploads go straight
  to the Codex box.
- **Storage stays JSON documents** (one atomic file per document, `store::apply`); search uses an
  in-memory index. ARCHITECTURE.md's `library.db` SQLite line is corrected.
- **Protection without replicas:** a scheduled, encrypted export of the Codex (collections and
  settings backups; **documents only, never media**: owner, 2026-11-22, see M13) to a folder the
  admin chooses (USB drive, NAS mount), with retention, plus a manual encrypted download. A recovery tool that re-seeds a Codex from a show box's copy
  comes later.
- **Settings:** backup and restore (with preview) only in the first release; templates and sync of
  chosen settings later.
- **Access:** Oriel's `app:vesper` site keys cover Codex (one pairing). Content edits: any paired
  client at every access level (as today). Collection and backup administration: admin (`open`:
  any paired client; `pin`: unlocked; `users`: signed-in admin). Backup lists are visible to any
  paired client; backup contents, preview, restore, export and import are admin only.
- **Replacement box:** a restore onto a new box may adopt the old box's server id (after the old box
  was removed from the site); the IDN device identity is always new and never backed up.
- **No internet dependency.** LAN-down resilience is low priority.

## Decisions (owner, 2026-11-23)

- **The conservative choices are confirmed**: those under M10, M11–M12 (and the show boxes') and
  M13, but the manual export's site part (below).
- **A manual export holds the site's identity only when asked** (`CreateExport.includeSite`, off
  by default; Oriel: a tick box "Include the site's identity"). Scheduled exports on the site's
  server always hold it. See "M13" below.
- **The Codex's own membership is part of Vesper**: the site's device list marks it `builtIn`,
  Oriel shows it as "Codex (built-in)" with no remove button, and the server refuses removing
  it (`409`).
- **Unused pairing keys** (Site Manager, not the Codex): only keys Vesper recorded as made for a
  pairing are revoked when still unused after 24 h; never a key picked by its name.

## Decisions (owner, 2026-11-22)

- **IDN hosts the media files** (owner, 2026-11-22). Codex refers to IDN media-library items
  (`AssetLocation::Library {id, sha256}`). M5–M7 are reworked onto IDN's library on the Codex
  box (IDN v0.3.1-Beta1/Beta3: lasting item IDs, changes, import, marks, trash, space); see "M5–M7
  on IDN's library" below. The show-box side (M8–M9) finds the Codex's library by its name
  (`Library::find_named`, Beta2); see "M8–M9: show boxes" below.
- **Services on the same box just join.** The Codex joins its own site through
  `host::Handle::join_own_site` (IDN Alpha97), approved at once; see below.

## Decisions (owner, 2026-11-21)

- **Switching a box's collection while something is live needs a confirmation.**
  `PUT /codex/assignment` answers `409 liveShow` (naming what is live: a slide, media, a prop)
  unless the request carries `confirm: true`; confirmed, it switches as before (the live slide
  is cleared).
- **Deleting a collection moves it to a collection trash** (`codex/collection-trash/<id>/`, the
  folder moved intact with a `deleted.json`). It disappears from the collection list and every
  normal view (its item trash entries too, which still expire after 30 days), and is listed by
  `GET /codex/collection-trash`, from where an admin restores it or deletes it for good (a
  second, audited delete: documents, change log and its item trash entries). Deleted
  collections never expire; the 30-day expiry stays for items. The collection a box shows still
  can't be deleted. The media of deleted collections count as used (marked in use in the
  media library).

## M5–M7 on IDN's library (2026-11-22)

- **The library** (`codex::library`): `LibraryServer::open(<data>/codex/library, "Codex")` on the
  box whose Codex role is `host`, at every load until it is open. IDN refuses a library whose
  index can't be read: the Codex reports it (`CodexStatus.mediaLibrary {available: false,
  problem}`), its library media are missing, uploads can't finish (`503`), nothing is wiped or
  recreated, and the next load tries again. Served to the site with the Codex's own membership
  (`serve(member)`, followed every site tick; the channel kept while the membership is). One
  folder per collection, by its name (made a plain folder name).
- **Migration** (`codex::media_migration`, resumable, `codex/library-migration.json`): every
  `codex/media/<sha256>.<ext>` is staged as `codex/library-import/<blob>/<original name>` and
  imported (moved) into the folder of the first collection that uses it; documents' `managed`
  locations (collections, collection trash, item trash) become `library {id, sha256}`. Files
  whose ending IDN doesn't take as media stay managed in `codex/media/` and move in at a
  later start once it takes them (since Beta3 the library takes every ending Vesper plays:
  `library::take_endings`). Documents holding a library location are written as schema 3
  (older servers refuse them rather than lose the location); others stay 2. Same bytes already in
  the library: that item, and the staged copy goes. `media-gc.json` goes.
- **Uploads**: Oriel's resumable REST upload API is unchanged (Oriel isn't an IDN member). On
  finish the checked file is imported under its uploaded name into the collection's folder
  (dedup by IDN), the asset saved with its library location and the item marked in use.
- **Probe and thumbnails**: IDN probes every item in the background with the Codex's prober
  (the media crate's probe); the media worker's probe of an asset shares it (one probe per
  file). IDN gives no thumbnails on the host side, so the Codex keeps `codex/thumbs/<sha>-320.jpg`.
- **Closing**: the server's stop closes the library with IDN's `close()` (index saved, the
  folder free for the next open; a second open in one program waits up to 10 s, then is
  refused: reported, nothing wiped).
- **Delete protection**: no more blob GC. The Codex `set`s its marks (holder `vesper-codex`) to
  every item a document uses, at start and after writes that change media references
  (debounced); unused media sit in the library unmarked, and the Codex never deletes library
  items (the owner does, through IDN's delete and trash).
- **Storage** from IDN's `space()` plus per-collection usage from the catalog.
- **Missing media / relink**: a library asset is available while its item is in the library;
  relink by content hash looks the SHA-256 up in the library first; the Codex follows the
  library's `changes()` and announces `codexChanged {media}` for the collections whose items
  changed or vanished. Linked media (roots) are unchanged.

## M8–M9: show boxes (2026-11-22)

- **The link** (`codex::link`): the Codex serves its site on **one channel** with its own
  membership; its handler answers `vesper.codex.hello`, `changes`, `index` and `docs` (JSON,
  `v: 1`) and hands every other request, file and upload to IDN's `LibraryServer` (its public
  `request`, `file`, `on_push`, `on_received`): one fingerprint for documents and media.
  Vesper's kinds are answered only to devices the Site Manager lists (not revoked). The bulk
  snapshot is `index` (the change-log position read first, then every document's kind, ID and
  SHA-256) plus `docs` in pages (answers stop at 8 MiB); documents travel as their files'
  bytes, so a show box keeps them exactly. After each change-log append the Codex sends
  `vesper.codex.changed {collection, seq}` to the boxes that asked about that collection in the
  last 10 minutes (a thread per push, short timeouts).
- **The show box** (`codex::mirror`): a thread follows the site. Enrolled in another site, the
  box starts its own channel with that membership (`CodexOptions.channel_port`, CLI
  `--codex-channel-port`: a fixed UDP port for firewalls), finds the Codex over that channel
  (IDN Beta4: `find_on_via` the fingerprint saved in `machine/codex.json`, else
  `find_named_via(channel, "Codex")`; one endpoint toward the Codex box, so the Codex's
  requests reach Vesper's handler), opens IDN's cache on it (`codex-cache/media`, cap `CodexOptions.cache_bytes`, 32 GiB, CLI
  `--codex-cache-gib`), and asks `hello`. The site hosts a Codex: the box's own Codex goes
  `dormant` (kept intact, read only, still shown) while the first copy arrives, then the box is
  a `client` (`machine/codex.json {role: client, collection, codex {serverId, fingerprint},
  ownCollection}`) and `reloadData` shows the copy. Leaving the site (or being removed) wakes
  the own Codex: `host`, `ownCollection` shown again (through the same reload).
- **The mirror**: `codex-cache/collections/<id>/{collection.json, portable/…, state.json
  {codexId, seq}}`. A first copy, a `resync`, a gap or another Codex compares the index with
  the local files (SHA-256) and fetches or removes only what differs; otherwise the change log
  is followed from the saved position (the last word per document, in seq order), the position
  saved after each batch (a restart resumes there). The Codex's pushes wake the box; it also
  polls every `CodexOptions.mirror_poll` (30 s). Changes of the shown collection are rebuilt
  from disk and swapped in under the Codex writer (`CollectionUpdate::Mirror`: the show follows
  like an edit), with `documentChanged {collection}` for what differs. The Codex unreachable:
  the box keeps what it has, `sync.reachable: false`.
- **Media**: the library items the shown collection's playlists and media bins use (their
  media triggers, and the media of the presentations they hold) are pinned (`Cache::pin`, after
  each change); a cue triggered (media, or a presentation becoming the current one) `want`s its
  items. `MediaLibrary` on a show box resolves library items to `cache.path(id)` only; not here
  yet is availability `copying` (the cue behaves like missing media, a `still copying` notice).
- **Status**: `CodexStatus.sync` (`CodexSync`: reachable, the Codex's server ID and fingerprint,
  last sync, seq, the Codex's seq, behind, problem, the cache's pinned / cached / copying /
  missing / failed / bytes / cap) and `dormantCollection`; `codexChanged {status}` when it
  changes meaningfully.
- **Writes** on a show box: write-through (M10, below). `PUT /codex/assignment` on a show box
  copies the collection first (`503` while the Codex can't be reached), then switches as on the
  Codex box.

## M10: write-through edits (done, 2026-11-22)

- **Where** (`codex::write_through`, a middleware of the REST routes on a show box): a fixed
  table of routes (`FORWARDED`) is forwarded; another (`CODEX_BOX`) answers `409
  codexElsewhere` with `ErrorResponse.codex` (`CodexBox`: server ID, name, fingerprint, REST
  base URLs); everything else is the box's own. Forwarded: the content writes (libraries,
  presentations, playlists, timers, messages, props, stage layouts), the item trash (its list
  and restore), relinks to a target, client folder match and re-root. Codex box: uploads,
  collection CRUD, the collection trash, emptying the trash, the relink search under roots
  (it reads the Codex box's disks for minutes, past a link request's timeout).
- **How**: `vesper.codex.write {collection, machine, client {access, id, name}, method, path,
  query, headers (If-Match, Content-Type, X-Client-Id), body, id, validMs}`. `id` names the
  write (the client's `Idempotency-Key`, else a new one): the box tries a write whose answer
  never came once more with the same id, and the Codex answers a repeated id with the first
  answer, never applying it twice. `validMs` is how long the box will still wait, measured on
  the box as it sends: relative, never a time of day, so a box whose clock is off still
  writes. The Codex counts it from the request's arrival on its own monotonic clock, cuts its
  wait for the writer to it and refuses (`503`) when less than `ANSWER_MARGIN` is left; the
  transit time isn't counted, and a write that lands after the box gave up is answered to the
  retry from the id memory. The Codex checks the route is
  in `FORWARDED` and runs the request through its own router (`tower::oneshot`) with an
  in-process `api::Forwarded` extension: `authenticate` takes the client from it, the change
  log's `by.machine` is the show box, and the content writer acts on the box's collection
  (`api::forwarded_collection`) instead of the Codex box's active one. The answer (status,
  `ETag`, body) goes back unchanged, plus the change-log position; the show box then runs a
  poll at once (`Mirror::refresh`; polls are serialized with their swap) before answering, so
  the client reads its own edit from the box.
- **The Codex box's addresses**: `hello` carries its REST port and its listening address
  (when not a wildcard); the show box adds the site server's host (its membership's
  discovery address) with that port.
- **Search**: the box's own collection locally; `all` or another collection by
  `vesper.codex.search` (`503` while unreachable).
- **Unreachable**: `503 unavailable` ("edits need the site's server …; the show keeps
  playing"). No offline queue.

Owner confirmed 2026-11-23: collection administration from a show box is not
forwarded (the plan has Codex management go straight to the Codex box, and admin checks
depend on the box's own PIN unlock / sign-in state) but answered with `codexElsewhere`; the
Codex trusts the show box for who the client is (the box is a listed machine of the site
and checked the client's site key itself) and for its server ID in `by.machine`; a forwarded
request from the show box's own trusted machine acts as the Codex box's `server machine`
client (only the forwarded routes); bodies up to 8 MiB are forwarded (the REST routes take
2 MiB); the box's `documentChanged` after a forwarded write carries no `clientId` echo or
revision (it comes from the mirror's swap).

## M14: search (done, 2026-11-22)

- **The index** (`codex::search`): in memory, one per collection, built over
  `CollectionContent` (not the files), with its own dictionary of folded words (lower case,
  accents of Latin letters removed, Vietnamese included; apostrophes inside words dropped) and
  postings per field. It follows each collection by comparing the content's document
  fingerprints (`CollectionContent::hashes`) with the ones it indexed: only documents added,
  changed or removed are re-indexed; collections no longer in the Codex (collection trash,
  deleted for good) are dropped, a restored one is indexed again.
- **When:** a thread at the lowest CPU priority builds it at start and syncs after every change
  of the documents (`Shared::set_data`, `set_codex`, `set_both` wake it: every Codex writer
  commit, a trash restore, collection create/delete/restore/purge, a switch, a reload). A search
  syncs first too, so it sees its own edits at once.
- **What:** presentations (name; details: song title, artist, authors, publisher, CCLI number,
  category, scripture reference; group names; slide labels; slide text; slide and presentation
  notes), libraries, playlists and folders, media assets (name, original file reference), themes
  (name, template slide names), props (name, slide text), messages (name, text), timers, macros,
  stage layouts. Not indexed: global groups, media bins, clear groups.
- **Queries:** every word must match the start of a word (anywhere in the document); `"…"` is a
  phrase of whole words in order within one field (the last word a prefix while the quote is
  open). Ranking: per word the best field it matches in (name 100, details/group/label/template
  25, origin 15, text 10, notes 5; a whole word × 5, a prefix × 4), +2000 when the name is the
  query, +1000 when it starts with it; then by name.
- **API:** `GET /api/v1/codex/search?q=&collection=&kinds=&limit=` → `SearchResults {hits,
  total}`; a hit has kind, id, collection and its name, title, the field, a snippet with the match
  marked, and the slide index (with slide and section IDs) for presentations. Default scope: the
  box's active collection; `collection=all`: every collection (not the trash).
- **Speed** (unit test, synthetic, 3000 presentations of 12 slides, 885,000 words; debug build
  on the dev box): built in ~0.9 s; queries 2–17 ms (a two-word phrase over common words 45 ms).
  An optimised build is several times faster.
- **Oriel:** the toolbar's presentation search uses it (names, slide text, groups, labels, notes,
  with the snippet), falling back to the name filter against servers without the `codex`
  capability (M15).
- **Show boxes:** the index code takes any `Source {id, name, content}`; a show box indexes its
  mirrored collection (the mirror's swap wakes it through `Shared::set_data`) and forwards
  `collection=all` or another collection to the Codex with `vesper.codex.search` (M10: `503`
  while it can't be reached).

## M11–M12: settings backups and restore (2026-11-22)

Built on the Codex box (`codex::backups`; wire types in `model::backup`, `protocol::backup`;
REST in the protocol README's Codex section):

- **Sets** (`backups/sets/<set>.json`): one per product and machine. Vesper: one per box, by its
  server ID, with its name and (for a machine of the site) its site fingerprint. Oriel: one per
  paired client, by its site key's id (`local` for the server machine's trusted clients).
  `product` is a string, so products to come need no Codex code.
- **Snapshots** (`backups/snapshots/<set>/<snapshot>.json`, `seq` per set) list items
  (`key`, `kind`, `id`, `name`, own `schemaVersion`, `sha256`, `size`); the bytes are blobs
  (`backups/blobs/<sha256>`, written before the snapshot). Same items as the newest: no new
  snapshot. Retention after every new snapshot (newest 10, plus the newest of the 14 most recent
  days and 8 most recent weeks *that have snapshots*), then unreferenced blobs go.
- **A Vesper box's items**: `portable/{screen,look,showSettings,mask,videoInput,audioInput}/`,
  `machine/{outputBinding,inputBinding,audioInputBinding,mediaRootBinding,audioDeviceConfig,
  fontSubstitutionTable}/`, `machine/server.json` (name and ID). An allowlist, checked again
  when a restore is applied.
- **When**: the box's settings are read from disk every minute (`BackupOptions::poll`); a
  snapshot daily (`interval`, `--backup-interval-hours`) and once they stayed changed for 10
  minutes (`change_delay`); `POST /codex/backups/snapshots` on demand. Reading the files
  instead of hooking every writer catches every path (API, `reloadData`, edits on disk).
- **Restore**: preview (per item, summary, what needs a restart); restore all or chosen keys;
  a `beforeRestore` snapshot first (the undo; the newest is reused when identical; the snapshot
  being restored is never pruned by it); files written atomically, never over a newer schema;
  then `reloadData` (screens, looks, outputs, show settings, audio device live; server name and
  font substitutions after a restart). The server ID is kept; device identities are never in a
  snapshot.
- **Replacement box**: `adoptServerId` only when the set's recorded site fingerprint is listed
  as `removed` by the site's devices (`409` otherwise, and for a set without a fingerprint).

**Show boxes over the link (done, 2026-11-22; `codex::backups::remote`).** The show box always
asks (designed while the Codex's requests didn't reach show boxes, IDN Beta3); since Beta4
the Codex also tells the box at once when it queues one (`vesper.codex.restore_queued`), and
the poll stays the fallback:

1. **Backup offer** (`vesper.codex.backup_offer`, box → Codex): a show box runs the same
   schedule as the Codex box (`Backups::tick`: daily, ~10 minutes after a change, every
   `poll`), and `POST /codex/backups/snapshots` on the show box offers at once. The box knows
   its set's newest snapshot from the last answer (in memory; after a restart the first look
   offers, and the Codex answers the newest when nothing changed). The Codex
   (`Backups::accept_from_box`) checks the offer against the device it came from: Vesper only;
   never the Codex box's own server ID; the offer's fingerprint must be the sender's; a server
   ID whose set another device offered is refused unless the site lists that device as
   `removed` (a box that joined again). The set records the sender's fingerprint.
2. **Restores of show boxes** (`codex::backups::restores`, `codex/backups/restores/<id>.json`):
   `POST …/restore` for another box (the set's own box, or `RestoreRequest.target`) checks the
   target has a set with a site fingerprint (it offered over the link), checks a replacement's
   takeover early, and queues it: `202 QueuedRestore` (`queued`). At each poll the box asks
   `vesper.codex.pending_restore` (matched by its device fingerprint); if one waits it offers
   its `beforeRestore` snapshot with `vesper.codex.restore_begin` (the Codex takes it, never
   pruning the snapshot being restored, calls `prepare_restore` against it and answers the
   package; `applying`), runs `apply_here` (files, `reloadData`) and reports with
   `vesper.codex.restore_result` (`applied` with the `RestoreResult`, `serverIdAdopted` for a
   replacement; or `failed` with why). A refusal at `restore_begin` marks it `failed`. Not
   taken within 24 h (`BackupOptions::restore_expiry`): `expired`; `applying` for an hour
   without a report: `failed`. `GET /codex/backups/restores[/{id}]`, `DELETE …/{id}` (cancel
   while queued), admins; finished ones are listed for 30 days.
3. **Preview for another box**: against its newest snapshot on the Codex (`currentAsOf`); a
   fresher one would need a Codex → box request (see [What's left](#whats-left)).

Owner confirmed 2026-11-23 (show boxes): one restore waits per box at a time; a box that never offered its settings over the link can't be a restore target; queued
restores expire after 24 h; restore states are admin-only to read (as restores are); a
fingerprint may offer under a new server ID without a check (adoption needs that); the
Codex box restoring another box's set onto itself needs an explicit `target` (the replacement
case).

Owner confirmed 2026-11-23: `machine/codex.json` (role, assignment), `site.json`
(PIN hash, sign-ins), fonts and the Site Manager's folder stay out of snapshots; only this box's
own set is restored over REST; adopting a server ID needs the old box *listed* as removed (a
box the site never listed can't hand its ID over); Oriel's set of the server machine's trusted
local clients is shared (`local`); retention counts periods that have snapshots, so a box that
was off keeps its older ones.

## M13: encrypted export and import (done, 2026-11-22)

Owner decisions (2026-11-22): scheduled exports use a passphrase an admin stores (REST, admins);
every manual export asks its own; the stored one lives in `machine/` (0600), is never answered
back, logged, snapshotted or exported, and without it scheduled exports don't run (the status
says why). **Documents only, never media**: the media folder needs its own backup (a NAS copy of
`codex/library/`), and every answer says so. Retention per site, 7 nightly + 4 weekly by default,
into a folder the admin sets (default `<data>/codex/exports/`), nightly at a set time. On the
site's server the export holds the Site Manager's folder: a scheduled export always, a manual one
only when the admin ticks it (`includeSite`, off by default; owner, 2026-11-23); its import is
the admin's choice and needs a restart.

Built (`codex::export`; wire types in `protocol::export`; REST in the protocol README's Codex
section, capability `codexExport`):

- **Format: an IDN backup** (`idn_open_protocol::backup::make`/`open`, kind `vesper-codex`; no
  crypto of Vesper's own). IDN's `make` backs up one folder as it is, so the export is assembled
  in a staging folder (`<data>/codex-export-staging/`, removed after) while the Codex writer and
  the settings backups are held (one consistent copy): `export.json` (`ExportManifest`),
  `codex/codex.json`, `codex/collections/<id>/` (documents, `collection.json`, `changes.jsonl`),
  `codex/backups/` (sets, snapshots, blobs). Over 512 MB (IDN's `MAX_SIZE`): `409`.
- **The site part** is IDN's own site backup, nested: `site/site-manager.idnbackup` is the
  running Site Manager's `host::Handle::backup(passphrase)` (IDN v0.4.28-Beta63): its folder
  without IDN's skip list (reports, logs, alerts, the audit, the MQTT store, `restore-pending`,
  its own backups folder) and a consistent copy of its open database, usable with IDN's own
  restore tools too. Importing it stages it through the running Site Manager
  (`Handle::stage_restore`, keeping the file's API keys and login tokens so paired PCs and
  signed-in people go on working) before anything else changes; IDN refuses it once other
  machines joined the site, and it takes the site's place at the next start. Neither works
  while the Site Manager isn't running (`409`). Only on the box that runs the site's Site Manager: in every
  scheduled export there, in a manual one only with `includeSite: true` (`409` when asked on a
  box that doesn't run it).
- **Not in it:** media, the item trash and the collection trash, uploads, thumbnails, the media
  library's index, anything of `machine/` (identities, the stored passphrase, settings).
- **Scheduled** (`export::schedule`): looked at every minute (`ExportOptions::tick`; tests use
  `every`); due when the newest file in the folder is older than the last slot passed, so a box
  that was off exports when it is back. Files `vesper-codex-YYYY-MM-DD-HHMMSS.vcodex`, written
  atomically; retention keeps the newest of each of `keepNightly` days and `keepWeekly` weeks
  that have exports (local time); nothing else in the folder is touched.
- **Import** (`export::import`): upload (`<data>/codex-import/`, an hour), preview with the
  passphrase (each collection `new`, `same`, `newer`/`older` by its newest change, `inTrash`;
  backup sets `present` by ID or by product and machine; the site part; the manifest), apply
  with explicit choices through the writer. Defaults: new collections added; existing ones kept
  unless in `replace`; backup sets this Codex lacks added (with snapshots and blobs), its own
  kept; the site never touched unless `site: true`.
- **Replace**: refused for the collection the box shows (as a delete is). The current copy goes
  to the collection trash first **as a collection of its own** (a new ID, "… (before import)"):
  with the same ID it could never be restored while the imported one exists, nor the imported
  one deleted while the trash holds the ID. The collection keeps its ID and its change log, which
  logs every document the import added, changed or removed (`by` the admin), so show boxes
  following it catch up through the log; `documentChanged`, `codexChanged`.
- **New collections** keep their exported change log; the Codex keeps its own ID (`codex.json`
  is not imported), so show boxes that followed the exported Codex resync by index once.
- **Site restore**: staged through the running Site Manager (`host::Handle::stage_restore`,
  before anything else of the import changes); IDN refuses it when machines other than this one
  joined the site (this box's own members don't count: the Codex's `join_own_site` membership
  and the hosted Node named as `Config::host`, IDN Beta64), and at the next start puts it in place before it opens the folder, setting it
  aside when it was staged a week ago or a machine joined since. `restartNeeded: true`. At that
  start the Codex's `join_own_site` finds its membership is of the site before, sets it aside
  (`machine/codex-member/old-site-<ID>/`) and joins the restored site anew with the same
  identity (IDN Beta5). The old Codex box's member stays in the restored site's device list,
  offline, until an admin removes it.
- **Media after an import onto a fresh box**: missing until the files are back; the relink
  search finds them by SHA-256 (in the library or under a media root; tested with synthetic
  media).
- **Small items in this run**: on a show box the settings backup routes (but offering its own
  snapshot) and the export/import routes answer `409 codexElsewhere` with `CodexBox`; the route
  table in `codex/api.rs` lists the backup and export routes; `mdns` is announced only while the
  server is announced over mDNS.
- **Oriel**: no Codex or backup settings view exists yet, so the manual download and the export
  settings are left to the Oriel redesign (which must say media isn't included and ask the
  passphrase twice, at least 8 characters). On the site's server the manual export offers a
  tick box **"Include the site's identity"**, off by default (`includeSite`).

Owner confirmed 2026-11-23: the trashes aren't exported; the importing Codex keeps
its own ID; collections in the collection trash aren't imported (restore or purge them first);
backup sets present here (same product and machine) are kept, the file's not merged; scheduled
exports catch up at once when the last slot was missed (and at once after the passphrase is first
stored); the export settings and the passphrase are the Codex box's (`machine/`), not part of the
export; the scheduled list and the settings are admin-only to read; an import keeps the uploaded
file at most an hour (4 at a time). Changed by the owner (2026-11-23): a manual export includes
the site part **only when asked** (`CreateExport.includeSite`, off by default; `409` on a box that
doesn't run the site's Site Manager); scheduled exports on the site's server always include it.

## IDN (from the IDN maintainers, 2026-11-20)

- **File channel (`channel/1`)**: peer-to-peer between enrolled machines; resumable; SHA-256
  checked; up to 64 GB per file; rate cap `channel.max_rate_mbps`; files only (a folder is many
  files). Library API: `idn_open_protocol::channel` (push/fetch, `PathSink`).
- **No backup API for programs**: Codex keeps its own settings backups (moved over the file
  channel).
- **No change notification or content-addressed store** for programs' documents: Codex keeps its
  own manifest and change log. (Media changes come from IDN's library, `changes()`, since the
  library took over the media files; see the 2026-11-22 decisions.)
- **Overlap**: IDN's site media library (§N.26) and IDN Data downloads overlap Codex. The clean
  room suggests Codex is the library (store and catalog) and IDN keeps the transport and media
  decoding (`idn_ffmpeg::media` probe/thumbnail). The owner decided otherwise (2026-11-22): IDN
  hosts the media files (see the decisions above).
- **The Codex box's own membership:** the Codex box (the site's server, which runs the Site
  Manager through `host::Handle`) needs its own site membership for `channel/1`. Done (IDN
  Alpha97): at the Site Manager's start the Codex calls `handle.join_own_site(dir, "Codex",
  DeviceRole::App)` (`codex::member`), idempotently (an existing membership is returned as it
  is), with `dir = <data>/machine/codex-member/`, and keeps the `Enrollment` for M8. Vesper wires
  no self-approval of its own. In the site's device list it is marked `builtIn` (owner,
  2026-11-23): Oriel shows it as "Codex (built-in)", part of Vesper, with no remove button, and
  the server refuses removing it (`409`: it would only join again at the next start).
- **Show boxes** use their own `Enrollment` and `Channel` (no IDN Node). Discovery runs through
  the site directory on the trust connection, with no multicast. Peers are addressed by
  fingerprint (`channel.devices()`).
- **Across buildings** the VPN must be **routed without NAT**. Every box must reach the Site
  Manager's discovery TCP port, and boxes must reach each other's channel UDP port, so Vesper sets
  a fixed `ChannelConfig.port` that the firewalls open. Throttle with `channel.max_rate_mbps`.

Never work around an IDN gap here: report it to the IDN maintainers.

## Layout

```
<data>/codex/                          only on the Codex box
  codex.json                           {schemaVersion, id, createdAt}
  collections/<colId>/collection.json  Collection
  collections/<colId>/portable/<kind>/<id>.json   same files and rules as today
  collections/<colId>/changes.jsonl    change log: seq, at, kind, id, change, revision, by
  library/                             the Codex's media library (IDN's site media library):
                                       a folder per collection, items with lasting IDs and
                                       SHA-256s; IDN's index, facts and trash in library/.library/
  library-migration.json               the old store moved into the library (resumable)
  library-import/<blob>/<name>         its staging
  media/<sha256>.<ext>                 the old managed store (what the library doesn't take)
  thumbs/<sha>-<w>.jpg                 media thumbnails by SHA-256 (cache, 320 px)
  uploads/<uploadId>.part|.json        resumable uploads (uploads/<uploadId>/<name> while imported)
  trash/<entry>.json  trash.jsonl      deleted documents and assets (30 days), the trash's index
  content-sets.json                    the content publish record (content on the library's sets)
  bin-sets.json                        the bins' sets and settings entries
  library-sharing.json library-pins.json   campus sharing; items pinned by hand
  collections/<colId>/pre-sets/        the documents before their first publish (kept)
  collection-trash/<colId>/            deleted collections, intact (no expiry), with deleted.json
  backups/sets/ backups/snapshots/ backups/blobs/<sha256>
  exports/                             scheduled encrypted exports (default folder; M13)
<data>/codex-cache/                    on a show box that isn't the Codex
  collections/<colId>/portable/...     mirrored documents, state.json {codexId, seq}
  media/                               IDN's library cache (`library::cache::Cache`, size-capped)
<data>/machine/codex.json              {role, collection (active), codex {serverId, fingerprint},
                                       ownCollection (the dormant own Codex's, on a show box)}
<data>/machine/codex-member/           the Codex's own identity in its site (never backed up)
<data>/machine/codex-export.json       scheduled exports' settings; codex-export-passphrase (0600)
<data>/codex-import/                   uploaded exports waiting for their import (an hour)
```

Roles: **host** (this box holds the site's Codex), **client** (mirrors one collection), **dormant**
(this box's own Codex, kept while it is a member of another site; leaving wakes it).

**Migration of a standalone install** (it becomes its own Codex): on first start without `codex/`,
move the collection kinds from `portable/<kind>` into `codex/collections/<new>/portable/<kind>` and
`media/` into `codex/media/` (same-filesystem renames), resumably (`codex/migration.json`). One
collection named after the server is created and made active. `pro-import` writes only into a
fresh folder (owner, interim): it refuses a data folder holding `codex/`, since it recreates
`portable/` and `machine/` and would destroy the box's identity, site membership, screens and
looks. A fresh import folder migrates the same way on first start.

**Joining a site that has a Codex:** the box's own Codex goes dormant (done, M8–M9); Oriel is to
offer uploading its collection to the site's Codex as a new collection (not built yet).

## Model (crates/model/src/codex.rs)

- `Collection {id, name, description?, color?, sortKey, purpose: content|signage|unknown, createdAt}`.
- Change log entry `{seq, at, kind, id, change: added|changed|removed, revision?, by}`; `seq` is
  monotonic per collection; compaction after 90 days or 10k entries (`resync: true` below the floor).
- Trash entry `{id, collection, kind, docId, name, deletedAt, expiresAt, by, document, subtree}`
  (a folder's sub-folders and playlists are deleted and restored with it).
- `BackupSet` (one per product and machine), `SettingsSnapshot`, `SnapshotItem` (content-addressed
  blobs), `RestorePreview`, `RestoreRequest` (with a `beforeRestore` snapshot as the undo). Snapshot
  items carry their own `schemaVersion`, so products that don't exist yet need no Codex code.
- Never in a snapshot: `machine/site-member/` and `machine/codex-member/` (device identities),
  `cache/`, `clients.json`, tokens.
- Retention defaults: last 10 snapshots plus 14 daily and 8 weekly; trash 30 days; change log 90 days.

## API outline

REST under `/api/v1/codex` with the protocol README's conventions (`If-Match`, `409` with
`current`, `400` with `field`), WebSocket `codexChanged {parts, collection?}` ("refetch these"),
`documentChanged` gains optional `collection`. Main routes: status; collections CRUD and the box's
assignment; `changes?since=`; search; resumable uploads (`Content-Range`, SHA check, dedup);
media list, relink (manual, upload, root search, client folder match, re-root); blobs and
thumbnails with `Range`; storage usage; trash; backup sets, snapshots, preview, restore; encrypted
export and import (M13); Oriel preferences backup. Existing content routes act on the box's active collection.
Servers with Codex announce the `codex` capability (M15).

Box to Codex over `channel/1` (JSON requests, `v: 1`): `hello`, `changes`, `index`, `docs` (the
bulk snapshot in pages of at most 8 MiB), `write` (carrying the original client for the audit),
`search`, `backup_offer`, and the box asking for queued restores (`pending_restore`,
`restore_begin`, `restore_result`); `changed` and `restore_queued` pushed to the boxes, with a
30 s poll as fallback; media through IDN's library (`library::cache::Cache`).

## Milestones

Each is a few hours. Integration tests go in `crates/vesper-server/tests/server/codex/` (one module
per area) inside the single server test binary; unit tests in `crates/vesper-codex/src/`.
Synthetic data only.
Gates every milestone: clippy `-D warnings`, the full workspace suite, bindings test after wire
changes, `cargo fmt -p <crate>` only.

| # | Milestone |
|---|---|
| M0 | ✅ Docs: PRODUCTS.md, ARCHITECTURE.md (one Codex per site, no replicas, Collections, JSON storage), protocol README Codex skeleton |
| M1 | ✅ Refactor `data::ShowData` into `CollectionContent` (the collection's documents, media dir, indexes) plus box config; `content::plan`, `showdocs`, `asset_path`, `with_content` on it. No behaviour change. |
| M2 | ✅ Codex store and layout, `Collection` type, `machine/codex.json`, resumable migration, load all collections, the active collection |
| M3 | ✅ Codex writer (serialized), collection CRUD and assignment, `GET /codex`, `codexChanged`, `documentChanged.collection`, access checks |
| M4 | ✅ Change log (seq, compaction, resync), trash and restore |
| M5 | ✅ Resumable uploads, SHA check, dedup, probe, media thumbnails (reworked 2026-11-22: imported into IDN's media library, IDN's prober) |
| M6 | ✅ Storage usage, ~~blob GC~~ (reworked: IDN's `space()` and catalog; "in use" marks instead of GC) |
| M7 | ✅ Missing media: availability, relink paths (reworked: library items, relink by SHA-256 in the catalog, following the library's changes) |
| M8 | ✅ Box-to-Codex link over `channel/1` for **documents** (one channel on the Codex for documents and its media library; `hello`, `changes`, `index`, `docs`, pushed `changed`; roles `dormant` / `client`, waking on leave) |
| M9 | ✅ Mirror of the documents: initial sync, following changes (push and poll, resync), sync status; media through IDN's `library::cache::Cache` (pins for scheduled media, on-demand fetch, its size cap, `copying` availability); never blocks render. The Codex's pushes reach show boxes since IDN Beta4 (one endpoint per box: the mirror finds the Codex over its own channel) |
| M10 | ✅ Write-through edits from a show box (`write` over the link, carrying the original client for the audit), conflicts across boxes (`If-Match` against the Codex's revision), 503 when the Codex is down; the mirror applies the box's own edits from the change log at once; uploads and Codex management answered `409 codexElsewhere` naming the Codex box; search beyond the box's collection forwarded (see "M10" above) |
| M11 | ✅ Backup sets and snapshots for Vesper and Oriel (schedule, on-change, retention); show boxes offer theirs over the link (see below) |
| M12 | ✅ Restore preview and restore (same box; show boxes and replacement boxes through restores queued on the Codex, taken at the box's poll) |
| M13 | ✅ Encrypted export (an IDN backup, documents only, never media) and import (preview, then apply); scheduled exports with a stored passphrase and retention; the site's Site Manager folder on the site's server (a manual export: only when ticked), restored at the next start (see "M13" above) |
| M14 | ✅ Search index (see "M14: search" above) |
| M15 | ✅ Protocol README's Codex section as one description, bindings checked (every Codex wire type exported), `ws_probe --codex` (status, collections, `--codex-search`, live `codexChanged` / `documentChanged`), the `codex` capability in `GET /api/v1/server` (Oriel's search fallback uses it) |

## What's left

- **Oriel's export and import UI**: the manual encrypted download (passphrase twice, at least 8
  characters; on the site's server a tick box "Include the site's identity", off by default),
  the scheduled exports' settings and the import preview, saying that media isn't
  included; left to the Oriel redesign (no Codex settings view exists yet).
- **Uploading a dormant collection**: a show box's own collection (dormant while it is in the
  site) uploaded to the site's Codex as a new collection, offered by Oriel.
- **Incremental mirror updates**: a show box rebuilds the shown collection's whole content from
  `codex-cache/` after each sync that changed it (`Mirror::swap`, `CollectionContent::load`); applying
  only the changed documents (as the Codex's writer does with `with_change`) would be cheaper on
  big collections, and could carry the forwarded edit's `clientId` and revision in its
  `documentChanged` (today they come without).
- **Oriel's redirect UI**: Oriel doesn't use the Codex management routes yet; on a show box they
  answer `409 codexElsewhere` with `CodexBox` (server ID, name, addresses), and Oriel is to
  offer connecting to the Codex box for uploads and collection administration.
- **Show boxes and settings backups in Oriel**: on a show box the backup routes (lists, Oriel's
  preferences) answer `409 codexElsewhere` naming the Codex box (M13); Oriel is to send them
  there.
- **Restore preview for another box** against its settings now (needs a Codex → box request;
  today against its newest snapshot on the Codex, `currentAsOf`).

**Version history and packages (done, 2026-11-28; `codex::history`, `codex::package`; the
protocol README's "Version history" and "Vesper packages"):**

- **Per-document version history** for presentations and playlists: the writer keeps the
  replaced document (`<collection>/history/<kind>/<id>/<version>.json`, Codex box only) at most
  once per `minIntervalMinutes` (default 10: one version per sitting), the newest `keep`
  (default 20), none older than `maxAgeDays` (default 90; `GET`/`PUT /codex/history/settings`,
  admins). Listed, read and restored as a new change (the replaced version kept first: the
  undo; a presentation keeps its library, a playlist its folder). Show boxes forward them.
  Oriel: the editor's Presentation inspector ▸ Version History….
- **Themes and macros** keep their last 20 replaced copies the same way (2026-12-03; every
  replace, one the same as a copy kept moving that copy up to now, none older than 90 days, fixed rather than the settings), for undo only: an action a
  copy holds comes back as it was (an undo of a theme template slide's delete, of a macro
  edit), after a restart too. No versions REST (`400`) and no history UI for them (the owner's
  call: undo, not versions).
- **Vesper packages** (a zip, format version 1, every entry with its SHA-256 in
  `vesper-package.json`): a whole collection with its media (`.vespercollection`, Oriel's
  Export ▸ Back Up Codex… and Import ▸ Codex Export File…) or a playlist with everything its
  items reach (`.vesperplaylist`, File / Export ▸ Package Playlist…). Import: upload, checked
  (hashes, version, schema), previewed against a collection (`new`, `same`, `differs`), applied
  into a new collection or an existing one with the Codex's rules (added with their IDs, same
  left alone, differing kept unless `replace`), media into the library by SHA-256, a library
  of the same name reused.
- **Who may back up and import** (owner, 2026-11-28: any operator by default, admin-selectable):
  `GET`/`PUT /codex/package-settings` (`PackageSettings {backup, import}`, each `operator` or
  `admin`, default `operator`; read by any paired client, changed by the site's admin, audited,
  kept on the Codex box; a show box answers `409 codexElsewhere`). Enforced on making a
  collection's package and on upload, drop and apply of an import (refusals `403`, audited);
  viewers never; a playlist's package stays anyone's; the encrypted `.vcodex` export stays
  admin-only. Oriel: Settings ▸ Backup & import (the choices disabled for a signed-in non-admin;
  changing asks for the PIN or a sign-in), and Back Up Codex… / Codex Export File… disabled with
  the reason when the user's role isn't allowed, the package dialog saying who may.
- **Not done:** macros and clear groups aren't in packages (the API can't write them yet);
  history for other kinds (themes, bins, show documents); history settings, package settings and package
  routes on a show box send Oriel to the Codex box (`409 codexElsewhere`) like the other
  Codex-box routes; the history isn't in exports or packages; a package is built whole on the
  Codex box's disk before its download (a large collection needs that much free space; no
  progress while it is made); importing an asset's media preparation (the prepared file comes
  in as the asset's file, `prep` is dropped).

Later (from the decisions): ProPresenter import through the API; merging duplicate media; several collections per box;
per-collection permissions; settings templates and sync; moving the Codex to another box;
recovery from a show box's copy; Bible translations; Narthex signage collections; SongSelect and
CCLI.

## Risks

VPNs that NAT between buildings (unsupported); the Codex as a single point of failure (hence the scheduled export);
regressions from the M1 refactor; resumable migration on real installs (tests use synthetic data
only); live-output contention on a Codex box that also runs outputs (caps and low priority for
hashing, probing, thumbnails and channel serving); version skew between Codex and show boxes; disk
space; backups hold secrets (encrypted exports, admin-only contents, never the device identity);
revision stability (serialization must stay deterministic).
