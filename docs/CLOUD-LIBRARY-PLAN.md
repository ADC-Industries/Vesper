# The media library in the cloud

A church whose server has a small disk can keep its media library in its cloud storage; the server
then keeps only what is needed soon. One switch, off by default (Vesper Site Manager ▸ Cloud backup ▸
Media library in the cloud). A server with plenty of disk needs nothing: the nightly backup copies
the library already.

## Who does what

IDN's library archive (`idn_library::archive`) moves the bytes; Vesper says what and when.

| | |
|---|---|
| **IDN** | Sends a copy of each file five minutes after it came in or changed (`copy_after_min`; all kinds but recordings, unless *Recordings too* is on). Checks the copy by its content. Removes a file here only after reading it again and looking at its copy (`verify_before_drop`, `drop_needs_content_check`), never one that is held, being read or replaced. Brings files back, the copy kept (`keep_copy_on_restore`), before anything it sends. Waits for storage that doesn't answer. |
| **Vesper** (`vesper-codex/src/cloud_library.rs`) | Which files stay, which go to make room, which come back and in what order; when nothing may be sent; what is held; the words people read. |

IDN's own rules for making room (`free_min_gb`, `after_days`) stay **off**: they leave every item a
program marks as in use, and the Codex marks each item any document uses (so nobody deletes it by
mistake), so nearly nothing would ever go. Vesper picks the files instead and asks for each with
`archive`, which has every safety check above.

**What stays here** (`codex::keep`, the rule the show boxes have): the media of playlists dated from
yesterday to 14 days ahead, marked "Keep downloaded", or used in the last 14 days; all media bins; in
every collection. Also fonts, what is live or open, files read in the last 14 days, and files under
1 MB. No IDN pins are set for these: a pin raises an item's revision, which would refuse an edit
someone has open. Vesper takes back its own request instead when a file is needed after all.

**Making room**: every few seconds, while the disk has less free than asked for, the files in both places
that needn't stay go, the longest unused first, as many as it takes.

**Coming back**, in this order: what a cue or a person asked for (the newest first), then the media of
the playlists above, soonest first, then bins and fonts. Everything else stays in the cloud.

**A service, a recording or a stream** (also Cantor | Live's): nothing is sent (`archive_hold_uploads`)
and no room is made. Files somebody asked for still come: the pause of all transfers during a service
(`auto_hold`) lifts while one is on its way, as it does for a restore. A server that
starts again in the middle knows its own pause and ends it the same way.

## A file only in the cloud, for each that uses it

| | |
|---|---|
| Screens, stage, signage | `asset_path` refuses it and the item counts as `copying`: the same as a show box's file that isn't there yet. The picture before stays, the operator is told, the file is asked for first. |
| What is live or open | Held (`LibraryServer::hold`), so it never leaves. Holds are looked at every second and at each cue. |
| Thumbnails, preview copies | Kept here. A stored thumbnail is served without the file; a file with none shows the placeholder. |
| Slide thumbnails with a picture behind | Drawn without the picture until it is back. |
| Converting media, probing | Wait: the file isn't here, so it is left until it is. |
| Send to…, Open from…, packages | A package needs the files: it is refused, naming how many are in the cloud, and they are asked for. Ask again when they are here. |
| Transcripts | IDN reads the sound from the storage itself. |
| Original files (PowerPoint) | Asked for, and said to be on its way. |
| Cantor \| Live's soundcheck | A recording in the cloud is asked for and the soundcheck refused meanwhile; one that plays is held. |
| Show boxes | They fetch from the library; IDN brings the file back first and the box's cache asks again until it gets it. Shown as on its way. |
| Mosaic Display | Gets its slideshow files pushed by the server: one not here is skipped until it is. |

## The nightly backup

IDN's nightly copy of the library leaves out what is only in the cloud, by itself. What is **in both
places** is in the nightly copy too, so it is stored twice until it leaves the server: the Site
Manager's own copy of the library can't be told to leave it out. The backup of the library stays on
all the same, because the index, thumbnails and transcripts are in it, and without them a new server
couldn't find the files in the cloud. The page says so in one sentence, and warns when the nightly
backup of the library is off.

## Turning it off

Everything comes back first. It is refused when that doesn't fit on the disk, with the two numbers.
Once all is here, the copies in the cloud stay until an administrator deletes them; each file is read
once more before its copy goes. Storage can only be changed for another once no file is there.

## A new server

The setting (which storage, no sign-in) is in the nightly backup (`codex/cloud-library.json`), so a
restored server knows where its files are. Files only in the cloud are listed at once; the media of
the next playlists come first. Until an administrator says **This server replaces the old one**
(`archive_take_over`), no copy the old server sent is ever deleted, because the old one may still be
running. There is no undo.

## When something fails

| | |
|---|---|
| Upload cut off, restart in the middle | Nothing half sent counts; the rule sends it again. |
| Storage away, sign-in refused, storage full | Files stay here, jobs wait, the page says it in plain words. A cue whose file is only there behaves like missing media, and says so. |
| The copy has other bytes, or is gone | The file here stays. If it was the only copy, the file can't come back, and the page names it. |
| Disk full while coming back | IDN refuses it before fetching; tried again after ten minutes, or at once when asked for. |
| File in use, or changed after its copy | It stays; a changed one is sent again. |
| Everything here is needed soon and the disk is still too full | Nothing goes; the page says so. |
