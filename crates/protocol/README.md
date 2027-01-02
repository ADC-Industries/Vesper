# `protocol`: the control protocol

How a client (the control app, a browser remote, a Stream Deck / Companion script) talks to the server. Every type on the wire is defined in this crate. The TypeScript types in [`bindings/`](bindings/) are generated from it, so the UI and the server cannot drift apart.

- **REST** (`/api/v1/...`) for documents (libraries, presentations, playlists, thumbnails, media), and for commands as `POST`.
- **One WebSocket** (`/api/v1/ws`) for live state, events, commands and live preview frames.
- **mDNS** so clients find servers on the LAN.
- **Pairing** so that only approved clients can control the show.

The server is **Vesper** (binary `vesper`) and the control app is **Oriel**. The `product_id!` macro in `src/lib.rs` spells the server's lowercase identifier in one place (it sets the mDNS type `_vesper._tcp`).

## Conventions

- JSON only. Fields are `camelCase`. IDs are UUID strings. Times are seconds (`f64`). Timestamps are RFC 3339 UTC.
- Enums with data are tagged with `"type"`, e.g. `{"type": "triggerSlide", ...}`. Plain enums are camelCase strings.
- Optional fields are omitted rather than sent as `null`. `ShowState` is the exception: its shape is fixed, so an empty part is `null` or `[]` and never missing.
- **Versioning.** `PROTOCOL_VERSION = 1` is a major version. It changes only when a change is incompatible. New fields, commands, messages and enum values are compatible changes, so a client must ignore anything it doesn't know. Model enums also carry an `"unknown"` value for that purpose.
- Model documents (`Presentation`, `PlaylistNode`, `Look`, `Screen`, `ClearGroup`, `MediaAsset`) are served in their stored form. See the `model` crate.

## Discovery

The server advertises `_vesper._tcp.local.` (DNS-SD) on the API port (default **5555**). Its TXT record holds:

| key | value |
|---|---|
| `id` | server ID (stable UUID): the key to remember a server by |
| `name` | display name (default: host name) |
| `version` | server software version |
| `proto` | protocol major version |
| `site` | the site's name (`SiteStatus.name`), only while the server runs its own site; it follows a rename. A joining PC lists the site by it, with the server's `name` as detail |

From Rust, `protocol::discover::discover(timeout)` (feature `discover`) returns the servers it finds, and `discover::Browser` streams found/lost events. The server's advertisement shares UDP 5353 with Avahi or Bonjour. Start the server with `--no-mdns` to turn it off. To list servers from a shell: `cargo run -p vesper-server --example ws_probe -- --discover`.

## Authentication and pairing

> PCs with app keys and roles, codes with a role, the access setups, sessions and the admin password: [Site access and pairing](#site-access-and-pairing), which wins where this section is shorter.

Church LANs aren't trusted networks. Every Vesper server is in an IDN site (see [Site](#site)), and a paired client's credential is a **named site API key**: one key per client, valid on every Vesper server of the site, listed in and revoked from the site's Site Manager.

1. **The server machine itself** (127.0.0.1 or ::1) is trusted without a key, so a control app on the same box just works. `vesper --no-trust-localhost` turns this off. A web page from elsewhere open in a browser there isn't: a request with an `Origin` other than the desktop app's (`tauri://localhost`, `http(s)://tauri.localhost`) or a page of the machine itself (`localhost`, `127.0.0.1`, `[::1]`, any port) needs a key like any other client; so does a change (anything but `GET`/`HEAD`) that a browser marks as sent by another page (`Sec-Fetch-Site: cross-site` or `same-site`) without such an `Origin`, and any request whose `Referer` names a page elsewhere. (The desktop app's `<img>` loads carry neither `Origin` nor `Referer`: plain reads keep the machine's trust.) Nor is a request addressed to any other host name, even one that resolves to the server machine (a page served as `http://oriel.test:5621/` reads its own origin without sending `Origin`, as after DNS rebinding): the `Host` header must be `localhost`, `127.0.0.1` or `[::1]` (any port; the desktop app's `tauri.localhost` too), for REST and the WebSocket alike, or the request is a remote client's.
2. **Any other client pairs once**, in one of two ways, the same at every server of the site:
   - **The code** the server shows: in its log and in `GET /api/v1/site/pairing-code` (the server machine and the site's admins), or a one-time code an admin minted (`POST /api/v1/site/pairing-codes`); the code's role becomes the PC's. At the site's server it is the server's own: it rotates after every use (it pairs one client, even if two send it at once) and every 10 minutes, and it can also change after repeated wrong tries (10 wrong codes from any addresses), so read it again if it was refused. At the site's other servers it is a code the site's Site Manager makes for that server (see below).
     ```http
     POST /api/v1/pair
     {"code": "482913", "clientName": "Booth laptop"}

     200 {"token": "idn1.eyJ2Ijox…", "clientId": "3f9a0c12d4e5"}
     ```
   - **A site admin's approval:** without `code`, the pairing waits for an admin to approve it in Vesper Site Manager ▸ Devices (`GET /api/v1/site/pairings`, see [Site](#site)):
     ```http
     POST /api/v1/pair
     {"clientName": "Booth laptop"}

     202 {"pairingId": "2d02f28b…32 hex…", "expiresInSeconds": 600}
     ```
     The client asks `GET /api/v1/pair/{pairingId}` (no key needed; the id is secret) every second or so: `202 PairPending` while it waits, `200 PairResponse` once approved (given once; a key approved at the site's server and not fetched before the pairing ends is revoked, since it reached no one), `403 forbidden` when refused (the message says why), `404 notFound` when it ended unanswered after 10 minutes, or a minute after its client last asked (or its server lost it). At most 3 pairings wait from one address (an IPv6 address's /64) at once, 64 in all: another answers `429 rateLimited`. A client that stops waiting (the operator goes back, or types the code again after `codeWrong`) takes the pairing back with `DELETE /api/v1/pair/{pairingId}` (no key needed): `204`, and it is gone from the site's waiting list (at the site's server it ends with `key_request_cancelled`, as on expiry; a relayed one is taken back at the site's server); `404` when it is unknown or already answered (an answer stays to be fetched).

   The site's Site Manager makes the key: audience `app:vesper` on any machine of the site, scope `control`, named `Oriel – <clientName>` (60 characters at most), living as long as IDN allows (10 years), or a year for a web browser (`"browser": true` in the request). Revoking it is the control. The token is shown once; `clientId` is the key's id. At most 5 pair attempts (with or without a code) per minute per IP address; past that, `429 rateLimited`. Without a site (the server's own Site Manager is off on the command line and it isn't in another site), pairing answers `503 unavailable`.

   **At a server of the site that isn't the site's server** (a relay), the pairing is relayed to the site's server; the relay keeps nothing, and the key works on every server of the site, also once the relay is gone. The code a relay shows is made by the site's Site Manager for that relay: six digits, good for 5 minutes, until it is used once, or until 5 wrong tries burn it; the relay shows the next one at once after a pairing with a code, and when it ends (`GET /api/v1/site/pairing-code` answers `503 unavailable` while the relay has none from its site yet). The relay passes the typed code on and never judges it: the site's server checks it, and **the right code is approved at once**, without anyone's click, so `POST /api/v1/pair` answers `200 PairResponse` (the relay waits up to 3 seconds for the site's answer). A wrong, used or expired code isn't refused: the pairing waits for an admin's approval at the site's server, like one without a code (`202`), and its `PairPending` says `"codeWrong": true` (in the first answer, or soon after when the site's server answers late), so the client can offer to type the code again. A relayed client's key lives 10 years even in a browser (the relayed request can't say what kind of client it is).

   **Only a pairing relay shows a code** (IDN v0.3.4-Beta11): the site gives its codes only to a machine it marked a relay (`SiteDevice.relay`); through any other machine of the site `GET /api/v1/site/pairing-code` stays `503` and every pairing waits for an admin's approval at the site's server. The site's server marks its **Vesper boxes** itself: a machine enrolled as an app whose name is the one every Vesper server joins with, `<name> (Vesper)` (for one approved in Vesper under another name, the name it asked with). It marks one as it joins (by code, approval here or in IDN's admin panel), and at its start every enrolled Vesper box not marked yet (an existing site after the upgrade). Never another machine (an IDN display box, a camera PC, another program's app; nor the Codex's own membership): the mark lets a machine's pairings be approved by its code with nobody's click. Each mark is in the Site Manager's audit (`relay`, by the `server machine`). An admin can take a mark off any machine or put one on a Vesper box (`POST /api/v1/site/devices/{fingerprint}/relay`; any other machine answers `409`); the site's server never marks a machine again once it marked it or an admin set it (`site.json` keeps which). Leaving the site or being removed ends the mark.
3. **Send the key on every request**, as `Authorization: Bearer <key>`. For the WebSocket, use the query parameter `?token=<key>`, because browsers can't set headers on a WebSocket.
4. **Checking** is local on every server, on every request and WebSocket upgrade: the site's signature, the audience, the scope `control`, the time, and the key not revoked. The site's server checks with its Site Manager; the site's other servers with their site membership, to which the site pushes every revocation, so a revoked key stops even on a server that can't reach the site's server. An open WebSocket is checked again every 2 seconds and closed with code `4003` once its key is revoked.
5. **Revoking:** `GET /api/v1/site/pcs` lists the site's PCs and `DELETE /api/v1/site/pcs/{id}` (a site admin) revokes every key of one; `GET /api/v1/site/api-keys` lists the site's keys (with when and where each was last used, and their PC); `DELETE /api/v1/site/api-keys/{id}` revokes one. It stops on every server of the site at once.
6. **Removed: credentials from before site keys** (`POST /api/v1/pair/upgrade`, `GET`/`DELETE /api/v1/clients`, `ServerInfo.upgradeCredential`): such a client pairs again. So does a client whose key belongs to no PC of the site.

People sign in (access `users`) or unlock admin (access `operatorPcs`) only for the site's admin actions, per session (`X-Vesper-Session`); running the show never needs either.

Without a valid key, everything except `GET /api/v1/server`, `POST /api/v1/pair`, and `GET` and `DELETE /api/v1/pair/{pairingId}` answers `401 unauthorized`. A paired client that calls a route reserved for the server machine gets `403 forbidden`. `GET /api/v1/server` reports `auth` as `local`, `paired` or `unpaired`, so a client can tell when it needs to pair. While the site's Site Manager isn't running (just after the server starts, during a restart of the site's link) a site key can't be checked: `GET /api/v1/server` says `unchecked` for it and every other route answers `503 unavailable`, never `401`. Keep the key and try again shortly.

## REST

| Route | Response |
|---|---|
| `GET /api/v1/server` | `ServerInfo`: `{id, name, version, protocolVersion, capabilities, auth, siteId?, inUse?}` (`siteId`: the site this server runs, 16 hex digits; a client holding keys of several sites sends the one whose `site` it is; `inUse: true`: a service, a recording, a stream or live captions are on, said only to the server machine and with a valid key: what can wait then does, or asks first) |
| `POST /api/v1/pair` | `PairRequest {code?, clientName, browser?, launcher?, appKeys?}` (`launcher`: a Vesper Launcher's machine ID, see [Updates](#updates)) → `PairResponse` (a named site API key, the PC's id and role; a Launcher's carries the PC's Oriel key too), or `202 PairPending` waiting for an admin's approval (a Launcher's carries `checkCode`: 6 random digits made for that request, which it shows while it waits and `GET /site/pairings` lists with the request as `checkCode`, so the person approving can compare) |
| `GET /api/v1/pair/{pairingId}` | a waiting pairing: `202 PairPending`, `200 PairResponse` (once), `403` refused, `404` ended |
| `DELETE /api/v1/pair/{pairingId}` | the client takes a waiting pairing back: `204`; `404` unknown or answered |
| `GET /api/v1/state` | `StateSnapshot`: `{revision, state}` |
| `POST /api/v1/commands` | any `Command`. Returns `CommandResponse {ok, revision?, error?}` with the error's HTTP status |
| `GET /api/v1/libraries`, `POST` | `LibrarySummary[]`; create → `201 DocumentRevision`. See [Editing content](#editing-content) |
| `PUT`, `DELETE /api/v1/libraries/{id}` | rename (`If-Match`) → `DocumentRevision`; delete (only when empty) → `DeletedDocuments` |
| `GET /api/v1/libraries/{id}/presentations` | `PresentationSummary[]` (sorted by name) |
| `GET /api/v1/presentations` | `PresentationSummary[]` (every library). A summary carries the presentation's `kind` (`song`: song metadata or arrangements; `scripture`: a passage; `media`: no text but media on its slides; else `text`) and, when known, `authors`, `copyrightYear`, `ccliNumber` (song metadata) and `theme` / `themeName` (the theme its slides follow, else the one they were made from). The list times, for sorting: `createdAt` and `modifiedAt` (the document's own, else its file's earliest known time: its first kept version, else the file's last write) and `lastUsedAt` (when **this** server last showed one of its slides live; per server, not synced) |
| `GET /api/v1/presentations/{id}` | `Presentation` (the full document: sections, slides, elements; `ETag` = revision) |
| `POST /api/v1/presentations` | `CreatePresentation` → `201 DocumentRevision` |
| `POST /api/v1/presentations/{id}/edits` | `PresentationEdit` → `PresentationEditResult` (optional `If-Match`: applied only to that revision) |
| `POST /api/v1/chordpro/parse`, `GET /api/v1/presentations/{id}/chordpro` | `ChordProParse` → `ChordProParsed` (a new, unsaved presentation); a presentation as ChordPro text. See [Chords](#chords) |
| `POST /api/v1/presentations/{id}/duplicate`, `/move` | `DuplicatePresentation` → `201`, `MovePresentation` (`If-Match`) → `DocumentRevision` |
| `DELETE /api/v1/presentations/{id}` | `DeletedDocuments` |
| `GET /api/v1/groups` | `GlobalGroup[]` (group pickers) |
| `POST /api/v1/groups`, `PUT`, `DELETE /api/v1/groups/{id}` | `CreateGlobalGroup {name?, color?, hotkey?, after?, document?}` → `201`; `UpdateGlobalGroup {name?, color?, hotkey?, after?}` (`If-Match`; `null` clears colour / hotkey, `after: null` = first); delete (into the trash) → `DeletedDocuments` |
| `GET /api/v1/presentations/{id}/slides/{slideId}/thumbnail?w=320` | JPEG, see [Thumbnails](#thumbnails) |
| `POST /api/v1/presentations/{id}/thumbnails?w=320` | `202 ThumbnailPrefetch {slides, cached, queued}` |
| `GET /api/v1/presentations/{id}/slides/{slideId}/render?w=960&hide=<id>,<id>` | PNG, see [Editor render](#editor-render) |
| `GET /api/v1/playlists` | `PlaylistTreeNode[]` (folders and playlists, nested, no items), each with `createdAt` / `modifiedAt` as presentations (`modifiedAt`: the name or the items; a move doesn't count) and, playlists only, `lastUsedAt` (when this server last showed one of its items live: a slide, or an audio playlist's track), `serviceDate` (`{date: "YYYY-MM-DD", time?: "HH:MM"}`: the day it is used, a calendar date without a time zone) and `keep` (absent: off; which servers [keep its media on their disk](#kept-playlists)) |
| `GET /api/v1/playlists/{id}` | `PlaylistDetail` (items with `displayName`, their own `name` if renamed, and the presentation's summary) |
| `GET /api/v1/playlists/{id}/media` | `PlaylistMedia {items: [{id, state, files, here, missing, progress}]}`: how the media of the playlist's items stand on this server's disk (items without media left out). `state`: `here`, `missing`, `elsewhere` (copied when wanted), `waiting` or `arriving` (a show box copying the site's Codex, or a restore from a backup); `progress` 0 to 1. Poll it while something isn't here |
| `POST /api/v1/playlists/{id}/media/first` | the same answer, after moving the playlist's media ahead of the rest of what is still to be copied here or restored: what a client sends when it opens a playlist |
| `POST /api/v1/playlists/{id}/ready-check` | `ReadyCheck {playlist, name, checkedAt, findings}`: what would go wrong with the playlist in a service. See [Check Ready](#ready-check) (capability `readyCheck`) |
| `POST /api/v1/playlists`, `PUT`, `DELETE /api/v1/playlists/{id}` | `CreatePlaylistNode` → `201`; `UpdatePlaylistNode` (rename / move, `If-Match`; a playlist's `serviceDate`, `null` = none, and `keep`: `{on: off \| everywhere \| servers, servers?: [{id, name}]}`, `id` a server's `GET /server` `id`; `400` for a folder; neither changes `modifiedAt`; a duplicate drops the date and keeps `keep`); delete → `DeletedDocuments`: a folder holding playlists or folders needs `?contents=up` (they move up a level), `trash` (they go with it) or `move&to=<folder>` (into that folder; no `to`: the top level), else `409` (what moved is in the answer's `moved`: see [undo of a delete that moved contents](#undo-moved-contents)) |
| `POST /api/v1/playlists/{id}/edits`, `/duplicate` | `PlaylistEdit` → `PlaylistEditResult`; `DuplicatePlaylist` → `201` |
| `GET /api/v1/looks` | `Look[]` |
| `GET`, `POST /api/v1/clear-groups`; `GET`, `PUT`, `DELETE /api/v1/clear-groups/{id}` | `ClearGroupEntry[]` (in their order) / `ClearGroupEntry` (the `ClearGroup` plus a `revision`; `ETag`, `If-Match` as for timers): the active collection's clear groups ("Clear All"): `name`, `targets` (what it clears, in order: `ClearTarget {layer, destination?}`, at most 32, none twice), `icon` (a name, 1–40 characters), `tint`. Create takes a partial body (a free "Clear group N" name, last in the list, clearing everything without `targets`) → `201`; delete → `204`; reorder with a `PUT` carrying a new `sortKey`. Any paired client, written through to the Codex as any content edit; `documentChanged {kind: "clearGroup"}` |
| `POST /api/v1/looks/import`, `POST /api/v1/looks/import/apply` | another program's looks, masks and audio inputs onto this server (Oriel's Import ▸ ProPresenter Library…): `LookImport {looks, masks, audioInputs?, audioInputBindings?, program?, decisions?, conflicts?, sameName?}` → `LookImportPreview {items: PackagePreviewItem[]}` / `LooksImported {added, replaced, same, kept, keptBoth, skipped, notes?, remapped?, noDevice?}`. See [Looks](#looks) |
| `POST /api/v1/looks`; `GET`, `PUT`, `DELETE /api/v1/looks/{id}`; `POST …/duplicate` | `LookEntry` (the `Look` plus a `revision`; `ETag`, `If-Match` as for screens); create (partial body; a free "Look N" name, last in the list) and duplicate (`DuplicateLook {name?}`, default "<name> copy", right after the original) → `201`; delete → `204`. See [Looks](#looks) |
| `GET`, `POST /api/v1/masks`; `GET`, `PUT`, `DELETE /api/v1/masks/{id}` (`?detach=true`); `POST …/duplicate` | `MaskEntry[]` / `MaskEntry` (the `Mask` plus a `revision`), same rules as looks; delete → `200 MaskDeleted {looks, screens}`. See [Looks](#looks) |
| `GET`, `POST /api/v1/video-inputs`; `GET`, `PUT`, `DELETE /api/v1/video-inputs/{id}` | `VideoInputEntry[]` / `VideoInputEntry` (the `VideoInput`, this box's binding `source?` and a `revision`); `PUT`/`DELETE` take `If-Match`; delete → `204`. See [Live sources](#live-sources) |
| `GET`, `POST /api/v1/timers`; `GET`, `PUT`, `DELETE /api/v1/timers/{id}` | `TimerEntry[]` / `TimerEntry` (each `Timer` plus a `revision`; `ETag`, `If-Match` as for screens); create → `201`, delete → `204`. See [Timers, messages and props](#timers-messages-and-props) |
| `GET`, `POST /api/v1/messages`; `GET`, `PUT`, `DELETE /api/v1/messages/{id}` | `MessageEntry[]` / `MessageEntry`, same rules |
| `GET`, `POST /api/v1/props`; `GET`, `PUT`, `DELETE /api/v1/props/{id}` | `PropEntry[]` / `PropEntry`, same rules; `POST` takes `fromSlide: {presentation, slide}`. A prop's `createdAt` / `modifiedAt` are the server's (a `PUT` can't set them; the list fills them as for presentations when the document has none) |
| `GET /api/v1/props/{id}/thumbnail?w=320` | PNG of the prop alone (alpha), `ETag` |
| `GET /api/v1/props/{id}/document`, `POST /api/v1/props/{id}/edits`, `GET /api/v1/props/{id}/slides/{slideId}/render?w=` | the prop as a one-slide `Presentation` for the Edit view; `PresentationEdit` → `PresentationEditResult`; editor render PNG |
| `GET`, `POST /api/v1/stage-layouts`; `GET`, `PUT`, `DELETE /api/v1/stage-layouts/{id}` | `StageLayoutEntry[]` / `StageLayoutEntry`, same rules; `POST` takes `template` (see [Stage display](#stage-display)) |
| `GET /api/v1/stage-layouts/{id}/document`, `POST …/edits`, `GET …/slides/{slideId}/render?w=`, `GET …/thumbnail?w=` | as for props: the one-slide document, edit ops, editor render, PNG of the layout as designed (`ETag`) |
| `GET /api/v1/stage-layout-templates`, `GET /api/v1/stage-layout-templates/{id}/thumbnail?w=` | `StageLayoutTemplate[]` `{id, name}` (`currentNext`, `lyricsClockTimer`, `notes`); a template's PNG |
| `GET /api/v1/screens`, `POST /api/v1/screens` | `ScreenEntry[]` (each `Screen` plus a `revision`); create → `201 ScreenEntry`. See [Screen configuration](#screen-configuration) |
| `GET`, `PUT`, `DELETE /api/v1/screens/{id}` | `ScreenEntry` (`ETag`); `DELETE` → `ScreenDeleted {outputs, looks}` |
| `PUT /api/v1/screens/{id}/color`, `PUT /api/v1/screens/{id}/corner-pin` | body `ColorCorrection` / `CornerPin` (missing fields = defaults; `{}` resets); saved and applied live, no `If-Match` (the last change wins) → `ScreenEntry`. See [Screen configuration](#screen-configuration) (capability `screenAdjust`) |
| `GET /api/v1/outputs`, `POST /api/v1/outputs` | `OutputEntry[]` (each `OutputBinding` plus a `revision`); create → `201 OutputEntry` |
| `GET`, `PUT`, `DELETE /api/v1/outputs/{id}` | `OutputEntry` (`ETag`); `DELETE` → `204` |
| `GET /api/v1/output-transports` | `OutputTransportInfo[]`: `{kind, label, supported, available, version, status, detail}` per transport (`idn`, `omt`, `display`, `sdi`); `idn` (IDN Open Protocol, compatible with NDI®) and `omt` (Open Media Transport) are always built in and report the library `version` |
| `GET /api/v1/themes`, `POST /api/v1/themes` | `ThemeSummary[]` (each with its template slides `{id, name, slide}`, `usedBy`: presentations following it, and `createdAt` / `modifiedAt` as presentations); `CreateTheme {name?, document?}` → `201 DocumentRevision`. See [Themes](#themes) |
| `GET`, `PUT`, `DELETE /api/v1/themes/{id}`; `POST …/duplicate` | `ThemeEntry {theme, revision}` (`ETag`); `UpdateTheme {name?, secondLanguage?}` (`If-Match`; omitted fields kept; `secondLanguage`: the [second-language style](#dual-language), batch 16); delete (`If-Match`, `?reassign=<theme>` or `?unlink=true`) → `DeletedDocuments`; `DuplicateTheme {name?}` → `201` |
| `GET /api/v1/themes/{id}/document`, `POST …/edits`, `GET …/slides/{slideId}/render?w=`, `GET …/slides/{slideId}/thumbnail?w=`, `GET …/used-by` | as for props: the theme as a presentation, edit ops, editor render, a template slide's PNG (`ETag`); `DocumentUse[]` (presentations following it, then messages using it) |
| `POST /api/v1/displays/{id}/identify` | a display no output uses shows its name, connector and mode full screen for 5 s → `204`; `404` for an unknown display, `409` when it isn't connected, an output uses it (identify its screen with `identifyScreens` instead) or it is already showing its name (capability `screenLayouts`) |
| `GET /api/v1/displays` | `DisplayInfo[]`: the monitors and projectors attached to this box, connected or not: `{id (connector, "HDMI-A-1"), index, name (EDID model, else the connector), manufacturer?, connected, modes: [{width, height, refreshMhz}] (largest first), preferred?, source? ("kms": driven directly on a box without a desktop; "window": a monitor of this computer's desktop, shown as a window; "fake": tests), position? ({x, y}, its top left on the desktop, window displays), primary? (true: the desktop's main monitor), boundTo: [outputId]}`. On a box with displays on more than one graphics card (an iGPU and a graphics card), a KMS display's `id` carries its card (`card1-HDMI-A-1`), since each card numbers its connectors from 1; a selector saved with the bare connector name still finds the one display it can mean (the only one of that name, else the one with the selector's model, else the only connected one). A window display's `id` is the OS monitor name (`\\.\DISPLAY2` on Windows, the output name under X11/Wayland) and its only mode is the desktop's current one (no mode switch). Also in `state.displays`, refreshed within about 2 s when a display is plugged in or out (capability `displays`). A display output binding's `transport.fullscreen: false` shows the screen in a plain movable window instead of covering the monitor (window displays only) |
| `GET /api/v1/media/{id}` | `MediaAssetInfo {asset, online, problem?}` |
| `GET /api/v1/media/{id}/file` | the file itself (supports `Range` and `If-Modified-Since`) |
| `GET /api/v1/media/{id}/used-by`, `GET /api/v1/props/{id}/used-by` | `DocumentUse[] {kind, id, name}`: the documents of the active collection that use the asset or the prop (a media element or action, a playlist item, a bin's item, a theme's asset, a prop action, a macro, …), presentations first, then playlists, props, macros, bins, themes, others; by name within a kind; `404` for one that isn't there |
| `GET /api/v1/media/{id}/thumbnail?w=320` | JPEG: an image decoded and scaled to `w` (never upscaled); for a video, its frame at about 10 % in (cached in memory); a generic placeholder for audio and for videos whose file is missing. `ETag`, `304`; `404` when an image file is missing |
| `GET /api/v1/media-bins` | `MediaBinNode[]`: the bin tree. Folders (from the bins' folder paths, `id: null`) hold sub-folders, then bins. Each node has `name`, `path`, `kind` (`folder` / `manual` / `watched`), `browser` (`media` / `audio`), `itemCount` |
| `GET /api/v1/media-bins/{id}` | `MediaBinDetail`: the bin's items `{id, name, kind (image/video/audio), asset, availability (online/missing), enabled, duration, addedAt?, lastUsedAt?}` (`duration`: seconds of a video / audio file, `null` for stills or unknown; `addedAt`: when the item was put in the bin, absent for items from before it was kept, kept with the bin; `lastUsedAt`: when **this** server last showed its asset live on the media, slide-media or audio layer, per server, not synced) |
| `POST /api/v1/media-bins`, `PUT`, `DELETE /api/v1/media-bins/{id}` | `CreateMediaBin {name?, folder?, browser?, after?, document?}` → `201`; `UpdateMediaBin {name?, folder?, after?}` (rename, move to another folder, reorder; `If-Match`); delete (into the trash; its media stays) → `DeletedDocuments`: a manual bin with items needs `?contents=trash` (they go with it) or `?contents=move&to=<bin>` (appended to that manual bin of the same browser, with their item IDs; the answer's `moved` says which: see [undo of a delete that moved contents](#undo-moved-contents)), else `409` (`up`: `400`, a bin's items have no level above it). See "Media bins and global groups" under Editing content |
| `POST /api/v1/media-bins/folders/delete` | `DeleteMediaBinFolder {browser?, folder: string[], contents: "up" \| "trash" \| "move", to?: bin}` → `DeletedDocuments` (the bins deleted; none for `up`): a bin folder (it exists while a bin is in it) deleted: `up` moves its bins and folders a level up, `trash` deletes its bins, `move` appends its manual bins' items to bin `to` and deletes its bins (the answer's `moved`: the bins moved up, or the items moved, see [undo of a delete that moved contents](#undo-moved-contents)). `404` when no bin is in that folder |
| `POST /api/v1/media-bins/{id}/edits` | `MediaBinEdit` → `MediaBinEditResult` (a manual bin's items) |
| `GET`, `POST /api/v1/audio-inputs`; `GET`, `PUT`, `DELETE /api/v1/audio-inputs/{id}` | `AudioInputEntry[]` / `AudioInputEntry` (the `AudioInput`: `name`, `audio` (its level `volumeDb`, `muted`, channel routes `channels`: device channel → bus channel; none = channels 1 and 2 as a stereo pair), and this box's binding `source?` and a `revision`); `source` is a capture device of this machine, `{"type": "device", "name"}` (a name from `/audio-input-devices`; any other source type → `400`); no name → "Microphone N"; names 1–64 characters, levels −96 … +12 dB; `PUT`/`DELETE` take `If-Match`; delete → `204`; `documentChanged {kind: "audioInput" \| "audioInputBinding"}`. See [Audio inputs](#audio-inputs) |
| `GET /api/v1/audio-input-devices` | `AudioInputDeviceInfo[]`: the machine's capture devices `{name, description, channels?, default?, busy?}` (`default`, the system's, first; then every device with inputs: on Linux the ALSA hardware devices by card and the sound servers' devices such as `pipewire`; WASAPI devices on Windows), listed without opening them |
| `GET /api/v1/audio-devices` | `AudioDeviceInfo[]`: the machine's playback devices `{name, description, available, problem?, channels?}` (`default`, then `hw:<card>,<device>` for every ALSA device; `problem` says e.g. that the server user is not in the `audio` group) |
| `GET`, `PUT /api/v1/audio-device` | the machine's `AudioDeviceConfig {device, channelMap?, masterGainDb?}` (`device: ""` = no local audio). `PUT` stores it and applies it at once (the device is reopened, the master gain set); `masterGainDb` must be −96 … +12 |
| `GET`, `PUT /api/v1/captions/config` | the machine's `CaptionsConfig {enabled?, source?, language?, model?, processor?, gpuDevice?, words?, keepMusic?, maxLines?, style?, audience?, stage?, network?}` (see [Live captions](#live-captions)). `PUT` validates (`badRequest`), stores and applies it at once |
| `POST /api/v1/captions/lines` | `PushCaption {text, final?}`: a caption line from another captioner (`204`; `conflict` while captions are off; at most 500 characters) |
| `GET /api/v1/captions/models` | `CaptionModel[] {name, sizeMb, note, downloaded}`: the speech models offered and which are on the server |
| `GET /api/v1/captions/gpus` | `CaptionGpu[] {index, name, discrete, memoryMb}`: the GPUs the speech worker can use, best first (asked of the worker, so it takes a moment; software renderers are never listed; empty on a server built without GPU captions) |
| `GET /api/v1/diagnostics` | `DiagnosticsReport` (fonts, missing media, unsupported features, load issues) |
| `GET /api/v1/diagnostics/idn` | `IdnDoctorReport`: IDN's network checks on the server's machine (IDN's doctor library and its GPU checks). `ran`, `level` (`ok`, `warning`, `problem`), `headline`, `problems`, `warnings`, `problem?` (why they couldn't run), `groups` (problems first: `{id, title, about, status, checks}`; each check `{id, subject?, title, status, explanation, fix?}` with IDN's stable ids and words; status `ok`, `skipped`, `warning`, `failed`; without an installed IDN Node its checks are `skipped`, "not used by this machine yet"), `facts` (IDN's facts as JSON). Operators and admins (`403` otherwise); takes a few seconds (one run at a time, a report from the last 10 s given again) |
| `GET /api/v1/server/details` | `ServerDetails {name, version, os, cpu?, cpus, gpu?, uptimeSeconds, products}`: this Vesper's own numbers (G9; `products`: `Vesper`, plus `Codex` and `Site Manager` when this box runs them). Other machines: `GET /site/devices` (`SiteDevice.machine`, as their IDN Nodes report it) |
| `GET /api/v1/server/programs` | `ProgramStatus[] {role, state, since, pid?, restarts, ended?: {at, why, error?}, crashes?: {at, why}[], startsAgainAt?, text?}`: the server's programs (`role`: `node`, the machine's IDN Node; `desk`, Vesper Cantor's sound desk; `display`, the screens, the outputs and Vesper's sound; `switcher`, Vesper Transept with its streams and recordings, and those of the screens; `control`, everything else) and how each does (`state`: `starting`, `running`, `down`, `stopping`, `off`: turned off, see the next line). A crashed program is started again at once, then after 1, 2, 5, 10 and 30 s; `ended` says how it last ended and its last logged error, `crashes` the times it did by itself in the last hour (oldest first), `text` what its absence means, in plain words. Notices with key `program-<role>` say the same as it happens. Empty when the server runs as one process (`--one-process`). Any client |
| `GET /api/v1/server/services` | `ServerServices {server, reachable, at, services: ServiceStatus[]}`: what this server does, one switch each: `screens`, `cantor`, `transept`, `codex` (its own library; off: it shows another server's) and `core` (always on). `ServiceStatus {id, name, about, enabled, state, locked?, problem?, uses, offMeans, restarts}`: `state` is `off`, `starting`, `running`, `stopping` or `down`; `locked` says why it can't be switched; `uses` who and what uses it now (`{kind: app/live/recording/streaming/machine, text}`); `offMeans` what stops. One that is off doesn't run; its settings and files stay. Any client |
| `PUT /api/v1/server/services/{id}` | `SetService {enabled, confirm?}` (admins, audited `services.set`) → `ServerServices`, once it is done or after 30 s (then `stopping` or `starting`). `409 liveShow` with `live` (the uses) without `confirm`; with it recordings are finished first. `409 conflict`: locked. `PUT /cantor {enabled}` and `PUT /transept {enabled}` are the same switches, refused in the same way (`confirm: true` in their body too) |
| `POST /api/v1/server/services/{id}/restart` | `RestartService {confirm?}` (admins, audited `services.restart`) → `ServerServices`: stopped in order and started again; `409` as above, for one that is off, and for `codex` (restart `core`). `core`: answered first, then the node and the control program are started anew (the apps connect again by themselves); the others go on |
| `GET /api/v1/site/devices/{fingerprint}/services`, `PUT …/services/{id}`, `POST …/services/{id}/restart` | The same for another Vesper server of the site, on the site's server (`409` elsewhere). One out of reach: `GET` gives what it last said since this server started, `reachable: false`; else `503`, or `501` when its Vesper is too old to be asked. `404`: not a Vesper server of the site |
| `GET /api/v1/server/faults` | `MachineFaults {faults, programs}`: what is wrong on this server's machine now, and which of its programs keep crashing. `faults`: `MachineFault[] {key, program, level, text, since}`, errors first, then `warning`, then `info`, each the oldest first; `program` is the name people know (`Sound desk`, `Screens`, `Livestream switcher`, `IDN connection`, `Server control`). They come from the machine's IDN Node (its own, and those the sound desk and the switcher hand it), from programs that crashed and aren't back, and from services that can't start (`problem`). `programs`: `ProgramRestarts[] {name, restarts, crashes, windowSecs, lastCrash?: {at, why}}`: those that crashed in the last `windowSecs` (an hour) and run again; `restarts` counts since the server was started. One that is still down is a fault instead: nothing is listed twice, and a restart somebody asked for is no crash. Any client |
| `GET /api/v1/site/devices/{fingerprint}/faults` | The same for another Vesper server of the site, on the site's server (`409` elsewhere), asked now. `404`: not a Vesper server of the site; `501`: its Vesper is too old to say; `503`: out of reach |
| `GET/POST /api/v1/site/alerts/acknowledged`, `POST …/acknowledged/undo` | The alerts somebody acknowledged: `AcknowledgedAlert[] {key, text, machine?, by, at}`, newest first (any paired client). `POST` `AcknowledgeAlert {key, text, machine?}` and `UndoAcknowledge {key}` (admins) answer the list after it; one that is there (or gone) already is no error. `by` is the server's: the signed-in user, else the PC. `key` names the alert and its occurrence, as `crates/protocol/src/alerts.rs` lists them (`fault:<fingerprint>:<MachineFault.key>`, `offline:<fingerprint>:<lastSeen>`, …; another kind: `400`), so the same problem later, or a worse one, is another alert. Once the server sees that one is over (it isn't there for a minute, where it can look), it drops it; a removed device's or PC's go with it; at most 500 are kept. Audited (`alert/acknowledge`, `alert/undo`), told as `siteEvent` `alert_acknowledged` / `alert_acknowledge_undone` (`detail.key`) and `siteChanged` `alerts`, `devices` |
| `GET /api/v1/server/stats` | `ServerStats {uptimeSeconds, process: {rssBytes?, threads?, openFiles?, heapInUseBytes?, heapFreeBytes?, rustHeapBytes?}, wsClients, screens: ScreenPacing[], videos: VideoStats[], audioXruns, caches: CacheSize[]}`: this server's health counters since it started (only going up; compare two readings): per running screen `ticks`, `lateTicks` (frames the clock skipped), `lateRenders` (video/transition frames finished after they were due), `renders`, `maxRenderMs`, `p95RenderMs`, `framesDropped` (its outputs, busy); per live video `shown`, `skipped`, `late`, `errors`; `process` from `/proc/self` (Linux; absent elsewhere), the heap's bytes in use and held free from glibc's `mallinfo2` (Linux with glibc; absent elsewhere; when `rustHeapBytes` is present they count only the C libraries' memory: FFmpeg, whisper, GPU drivers), `rustHeapBytes` the memory the server's Rust allocator (mimalloc, the default build) has committed (absent on a build without it); `caches` (`{name, entries, bytes}`, bytes 0 when not counted): the renderer's caches (published every few seconds while it works: decoded images, glyphs, slide layers, uploaded images, video textures) and the thumbnails' memory caches. Read by the soak harness (`docs/SOAK-PLAN.md`) |
| `GET /api/v1/fonts` | `FontList {families: [{family, faces: [{weight, italic, postscriptName}], library?}], substitutions: [{family?, postscriptName?, replacementFamily, installed}], fallbackFamily}`: what the server can render (font pickers): its system's fonts, `<data>/fonts` and the media library's fonts on this box (`library: true` on a family with a face from the library; a library face wins over any other of the same family, weight and style, so every box renders it alike) |
| `GET /api/v1/fonts/missing?presentation=ID` or `?playlist=ID` | `MissingFonts {boxes: [{name, thisBox?, missing: [{family, weight, italic?}]}]}`: per box, the fonts the presentation (or the playlist's presentations) use that the box has neither from the media library nor in its system (their text renders in a substitute there); this box first, then, on the box hosting the Codex, the show boxes following the shown collection as each told it at its last poll (boxes heard from in the last 24 hours); only boxes lacking something (empty: every box has every font); `404` for a presentation or playlist not in the shown collection; `400` without exactly one of the two |
| `GET`, `POST /api/v1/macros`; `GET`, `PUT`, `DELETE /api/v1/macros/{id}` | `MacroEntry[]` (in their order: sort key, then name ignoring case, then ID) / `MacroEntry` (the `Macro` plus a `revision`; `ETag`, `If-Match` as for timers): the active collection's macros: `name`, `color`, `icon` (a name, 1–40 characters), `collections` (the macro collections it is in, by name: 1–64 characters each, at most 32, none twice ignoring case; a collection exists while a macro is in it, like a media bin's folder, and lists its macros in macro order: "Add to" adds a name, "Move to" replaces them), `actions` (at most 64, the [slide actions](#actions)' kinds; checked as in edits, new or changed ones only: delay 0–3600 s, a communication message at most 64 KiB; a communication action never to this machine, see [actions](#actions)), `runOnStartup` (run once the server's show is up, in macro order, on the servers whose own `GET`, `PUT /api/v1/startup-macros` setting `{runHere}` is on: off by default, machine-local in `machine/startup-macros.json`, `PUT` by an admin and audited as `server.startupMacros`, used at the next start; Oriel: Settings ▸ General ▸ This server). Create takes a partial body (a free "Macro N" name, last in the list, no actions) → `201`; delete → `204`; reorder with a `PUT` carrying a new `sortKey`. Any paired client, written through to the Codex as any content edit (show boxes forward it); `documentChanged {kind: "macro"}`. `triggerMacro` runs one (capability `macros`) |
| `GET`, `PUT /api/v1/remote-compat` | `RemoteCompatStatus {enabled, port, listening, listeningPort?, problem?}`; `PUT` takes `UpdateRemoteCompat {enabled?, port?}`, stores it on the box and applies it at once. See [Remote API compatibility](#remote-api-compatibility) (capability `remoteCompat`) |

**Capabilities.** `GET /api/v1/server`'s `capabilities` lists what the server offers, so a client can hide what an older server lacks (and ignores flags it doesn't know):

| flag | |
|---|---|
| `ws` | the WebSocket (`/api/v1/ws`) |
| `commands` | commands, also as `POST /api/v1/commands` |
| `thumbnails` | slide thumbnails ([Thumbnails](#thumbnails)) |
| `preview` | live preview frames ([Live preview](#live-preview)) |
| `pairing` | pairing and site keys ([Authentication and pairing](#authentication-and-pairing)) |
| `mdns` | announced over mDNS ([Discovery](#discovery)); absent while it isn't (`vesper --no-mdns`, or the announcement failed) |
| `mediaFiles` | media files over REST (`GET /api/v1/media/{id}/file`) |
| `reload` | the `reloadData` command |
| `mediaBins` | `GET /api/v1/media-bins` |
| `screenToggles` | `setScreensEnabled` |
| `screenAdjust` | a screen's `color` and `cornerPin`, and their routes `PUT /api/v1/screens/{id}/color`, `/corner-pin` |
| `fillKey` | an output's `target` can be `fill` or `key` (a Fill/Key pair for a hardware keyer) |
| `screenLayouts` | a screen's `arrangement` (Single / Mirror / Grouped / Edge Blend), an output's `tile` and `region`, `placeholder` outputs, `POST /api/v1/displays/{id}/identify` ([Screen configuration](#screen-configuration)) |
| `macros` | `/api/v1/macros` and the `triggerMacro` command |
| `remoteCompat` | the Remote API compatibility layer and its setting (`/api/v1/remote-compat`) |
| `streaming` | recording and streaming a screen: `/api/v1/streaming…`, `/api/v1/recording/…` ([Recording and streaming](#recording-and-streaming)) |
| `updates` | the site's update channel and the Vesper Launchers' reports (`/api/v1/updates/…`, [Updates](#updates)) |
| `mosaic` | the site's display boxes, their screens and channels (`/api/v1/mosaic/…`, [Mosaic](#mosaic)) |
| `signage` | the site's signage channels, playlists, feeds and override (`/api/v1/signage/…`, [Signage](#signage)) |
| `translate` | offline machine translation of slides into a second language: the box's models and previews (`/api/v1/translate/…`, [Machine translation](#machine-translation)) |
| `readyCheck` | the [Check Ready](#ready-check) of a playlist (`POST /playlists/{id}/ready-check`) |
| `exports` | a presentation's slides as a PDF or pictures, a playlist's order of service as JSON or a PDF ([Exports and printouts](#exports-and-printouts)) |
| `transept` | Vesper Transept's switcher engine in this server and its PTZ cameras (`/api/v1/transept/…`, [Transept](#transept)) |
| `transeptVideo` | Transept's preview video socket, `GET /api/v1/transept/video` ([Transept](#transept-video)) |
| `transeptIdnMedia` | Transept's Program, Preview and multiview offered as IDN sources: the video socket's `idn` format ([Transept](#transept-idn-media)) |
| `transeptStreams` | Transept's streams and recording (`/api/v1/transept/streams…`, `…/recording…`, [Transept](#transept-streams)) |
| `transeptLibrary` | Transept's inputs, scenes made here, layers, global layers and titles (`/api/v1/transept/…`, [Transept](#transept-library)) |
| `transeptRundowns` | Transept's rundowns: the service's items in order, the active rundown and stepping through it (`/api/v1/transept/rundowns…`, `/api/v1/transept/rundown…`, [Transept](#transept-rundowns)) |
| `transeptCaptions` | Transept's captions: closed captions in the stream's and recordings' video, a band in the picture, from Vesper's live captions or typed (`/api/v1/transept/captions…`, [Transept](#transept-captions)) |
| `transeptThumbs` | Transept's scene thumbnails drawn by the engine (`GET /api/v1/transept/scenes/{id}/thumbnail`) and the multiview's layout chosen (`PUT /api/v1/transept/multiview`, [Transept](#transept-multiview-layout)) |
| `cantor` | Vesper Cantor's mixing desk in this server: its state, commands, plugins and meters socket (`/api/v1/cantor…`, [Cantor](#cantor)) |
| `transcripts` | Transcripts of recordings, made on this server when a person asks (`/api/v1/transcripts…`, [Transcripts of recordings](#transcripts-of-recordings)) |
| `phones` | The site's phones, `/api/v1/phones…` ([The site's phones](#site-phones)) |
| `cantorIdnHeadphones` | The Cantor headphones socket's `format=idn`: the desk's IDN source and the headphone bus's two channels for a PC that receives them as IDN media ([Cantor](#cantor-idn-headphones)) |
| `ping` | the WebSocket heartbeat (`ping` / `pong` messages) |
| `screenConfig` | screens and output bindings over REST ([Screen configuration](#screen-configuration)) |
| `identifyScreens` | `identifyScreens` |
| `testPatterns` | `setTestPattern` |
| `editing` | content editing ([Editing content](#editing-content)) |
| `site` | the IDN site and its Site Manager ([Site](#site)) |
| `codex` | Vesper Codex: collections, change log and trash, media library and uploads, missing media, storage, search, settings backups and restore, show boxes ([Codex](#codex)). Every Vesper server with the module says it, a show box too; what the box is to the site's Codex is `GET /api/v1/codex`'s `role` |
| `codexExport` | the Codex's encrypted export and import ([Export and import](#codex-export)); servers with `codex` but without it exist |
| `themeEditing` | themes are created, edited, duplicated and deleted, and slides follow them ([Themes](#themes)) |
| `lookEditing` | looks are created, edited, duplicated, reordered and deleted, and play their own transition when made live ([Looks](#looks)) |
| `masks` | masks are documents (`/masks`) that looks draw over audience screens ([Looks](#looks)) |
| `scripture` | Bible translations, references, passages, search and presentations from a passage ([Scripture](#scripture)) |
| `presence` | who has what open, and edit locks ([Presence and edit locks](#presence-and-edit-locks)) |
| `presenceBrowsing` | presence places `show` and `timers`; props and timers take edit locks ([Presence and edit locks](#presence-and-edit-locks)) |
| `displays` | display outputs: `GET /api/v1/displays`, `state.displays`, and `display` output bindings with a mode ([Screen configuration](#screen-configuration)); older servers refuse `display` bindings |

**CORS.** Every `/api/v1` route answers cross-origin requests from any origin and allows the `Authorization` and `Content-Type` headers (the packaged desktop app's pages come from `tauri://localhost`). Preflight `OPTIONS` requests need no token. Exposed to the page: `ETag`, `Content-Range`, `Accept-Ranges`, `Content-Disposition`, `X-Codex-Export-Note` and `X-Codex-Media-Included` (an export's file name and note).

**The control UI.** `vesper --ui-dir <dir>` (default: `apps/oriel/dist` under the working directory, when it exists) serves the built control app at `/`, with unknown non-API paths falling back to `index.html`, so a browser on the LAN can open `http://<server>:5555/`. Vesper Site Manager's browser build is served at `/admin/` (`http://<server>:5555/admin/`) from the UI folder's `admin` folder, or from `apps/site-manager/dist` under the working directory in a development run: the site's administration and the server's maintenance pages, without the show; its pages are in the address's hash (`/admin/#/pcs`). The same build has the musicians' mix page, served at `/mix/` ([In-ear packs](#in-ear-packs)). The files need no token; each app pairs itself (a browser on the server machine itself is trusted local: the site's admin without pairing).

Errors come back as `{"error": {"code": "notFound", "message": "presentation … not found"}}`. Validation errors also name the request field, `{"error": {"code": "badRequest", "message": "…", "field": "transport.sourceName"}}`, and an edit conflict carries the current document: `{"error": {"code": "conflict", …}, "current": {…ScreenEntry…}}` (`current: null` when it was deleted).

| code | HTTP | meaning |
|---|---|---|
| `badRequest` | 400 | malformed JSON, bad arguments |
| `unauthorized` | 401 | no or bad key, a revoked key, wrong pairing code |
| `forbidden` | 403 | route reserved for the server machine |
| `notFound` | 404 | unknown presentation, slide, look, … |
| `conflict` | 409 | not possible in the current state (e.g. `next` before any trigger), an `If-Match` mismatch, or a stored document from a newer server version |
| `liveShow` | 409 | something is live on the box that the request would take off the screens; send it again with `confirm: true` (see [Codex](#codex)) |
| `locked` | 423 | someone else holds the document's edit lock ([Presence and edit locks](#presence-and-edit-locks)); the message names them |
| `rateLimited` | 429 | too many pair attempts, uploads or upload chunks at once |
| `insufficientStorage` | 507 | a media upload would leave less disk space free than the server keeps (5 % plus 2 GiB) |
| `incompatibleProtocol` | 400 | client and server majors differ |
| `wsOnly` | 400 | command needs the WebSocket (previews) |
| `notImplemented` | 501 | defined in the protocol, not implemented by this server yet |
| `unavailable` | 503 | renderer gone or server shutting down; the Codex's media library isn't open (an upload's finish); on a show box, a content edit (or a search beyond its collection, or its assignment) while the site's Codex can't be reached; the site's Site Manager is too busy, or can't read one of its files, just now (a sign-in, storage, cloud backup): the message says to try again |
| `codexElsewhere` | 409 | on a show box: uploads and Codex management belong to the box that holds the site's Codex; the body's `codex` (`CodexBox`) names it |
| `otherIdnNode` | 409 | Vesper Mosaic's loopback `POST join`: the machine's IDN Node runs in another program, so the box's service can't join it (not worth trying again) |
| `siteRunHere` | 409 | `POST /api/v1/site/leave` on a server that runs its site itself: there is no other server's site to leave. The answer's `site` `{siteName, serverName}` (beside `error`) names the site and this server; to make it part of another server's site, join that one (Vesper Site Manager ▸ Security) once this site's other machines are gone |
| `internal` | 500 | a bug or an I/O error |

## WebSocket

Connect to `ws://<host>:5555/api/v1/ws?protocolVersion=1&token=<key>`. Omit `token` on the server machine itself. The server closes the socket with code `4003` when the key is revoked while it is open (`4001`: an incompatible protocol version).

```text
client                                                     server
  ── connect ─────────────────────────────────────────────►
  ◄── {"type":"hello","server":{"id":"…","name":"Booth","version":"0.1.0","protocolVersion":1}}
  ◄── {"type":"state","revision":7,"state":{…}}
  ◄── (recent notices)
  ── {"type":"command","id":1,"command":{"type":"next"}} ─►
  ◄── {"type":"state","revision":8,"state":{…}}             (to every client)
  ◄── {"type":"result","id":1,"ok":true,"revision":8}       (to the sender)
```

- **Events only.** `?stream=events` (Vesper Site Manager, which has no show state): the server sends no `state` messages at all (not on connect, not before a `result`), and none of the operator's live meters (`audioLevels`, `timerTick`, `transeptSoundLevels`): `hello`, the events (`siteChanged`, `siteEvent`, `codexChanged`, `documentChanged`, notices, `presenceChanged`, `sourcesChanged`, `transeptChanged`, `servicesChanged`) and the replies. Commands still work; their results carry the revision as usual.
- **Version check.** Send `protocolVersion` in the URL, or as the first message: `{"type":"hello","protocolVersion":1,"clientName":"Booth"}`. If the major differs, the server sends `{"type":"error","error":{"code":"incompatibleProtocol",…}}` and closes the socket with close code **4001**.
- **State.** The server sends the full `ShowState` on connect and again after every change, with a `revision` that only ever goes up. A slow client may skip revisions: only the newest state matters, and there are no diffs in v1. Screen frame counters and measured fps are refreshed with every state, and at least every 10 s while they change.
- **Results.** Every command gets a `result` with the same `id`, even one the server cannot read: a command `type` it does not know (a newer client) is answered `notImplemented`, bad fields `badRequest`. Only a message that is not a command with an `id` gets an id-less `{"type":"error",…}`. A successful result carries the `revision` of the state that includes the command's effect. That state is always sent *before* the result, so when the client reads a result, its state is already current. A command that changes nothing (e.g. `next` at the very end) returns the current revision.
- **Events.** `{"type":"documentChanged","kind":"presentation","id":"…","change":"changed"}` means: refetch that document over REST. The server sends it when its data is reloaded (`reloadData`), after every screen configuration edit (kinds `screen`, `outputBinding`, `look`, `mask`) and after every content edit (kinds `presentation`, `library`, `playlistNode`); `change` is `added`, `changed` or `removed`. Content edits add `revision` (the document's new revision), `clientId` (who made it: the edit's `clientId` or the `X-Client-Id` header) and, for edit ops, `ops` (the ops as applied), so a client holding the previous revision can patch its copy and a client can skip its own edits. A collection's documents carry `collection` (see [Codex](#codex)); `codexChanged` says which Codex lists to refetch.
- **Services.** `servicesChanged {services: ServerServices}`: a service of this server was turned on or off, starts, stops or is down (`GET /api/v1/server/services`; every client gets it, at most twice a second). Who uses a service changes without an event: ask when it matters.
- **Notices.** `{"type":"notice","level":"warning","message":"12 media files missing in 'Morning Light'","key":"missingMedia:…"}` carries something an operator should see. `level` is `info`, `warning` or `error`. Notices with a `key` are *rolling*: a later notice with the same key **replaces** the earlier one (clients update the toast instead of adding one), and a newly connected client only gets the newest of each key. Keys in use:

  | key | when |
  |---|---|
  | `missingMedia:<presentation id>` | a presentation with missing media files is opened (thumbnail prefetch) or triggered: one summary, once per presentation per data load |
  | `fonts` | the set of fonts not matched exactly grows: count plus the most used few |
  | `unsupported` | a new unsupported feature is met while rendering |
  | `notes` | a new render note (template not found, render failure, …) |
  | `lagged` | this client was too slow and missed events (`documentChanged`, `codexChanged`, …): it reloads what it shows (lists, the open documents) as after a reconnect |

  Output errors and load problems have no key. The full lists are always in `GET /api/v1/diagnostics`.
- **Heartbeat.** `{"type":"ping","id":5}` is answered at once with `{"type":"pong","id":5}`. Browsers cannot see WebSocket ping frames, so clients use this to notice a dead link.
- **Ordering.** Each connection's commands run in the order sent. Commands from all clients go through a single owner of the show state and are applied one at a time.
- The server sends WebSocket pings every 20 s and drops a client it has heard nothing from (not even the pong every WebSocket client answers a ping with) for 60 s. Pings go out ahead of everything else, so a client busy receiving previews on a slow link still gets them. It never accepts binary frames from clients.

### Commands

| `type` | fields | |
|---|---|---|
| `triggerSlide` | `presentation`, `slide` (ID) **or** `index`, `playlistItem?: {playlist, item}`, `step?`, `transition?` | slide goes live; its background media too (image or video). `step` picks the occurrence of a repeated slide (its place in the play order, see Navigation). `transition` overrides the slide's / presentation's for this change, see [Transitions](#transitions) |
| `next`, `prev` | | next/previous enabled slide (see below) |
| `triggerPlaylistItem` | `playlist`, `item` | a presentation starts at its first enabled slide; media goes to the media layer; an audio file goes to the audio layer (and, from an audio playlist, the playlist plays on: see [Audio](#audio)) |
| `clearLayer` | `layer` (`slide`, `media`, `announcements`, …) | |
| `restoreLayer` | `layer` (`media`, `slide`, `announcements`, `props`, `messages`, `audio`) | brings back what the last clear took off the layer while it is still empty (`state.restorableLayers` lists those layers): `clearLayer`, `clearAll`, clear groups, clear actions and `mediaStop` keep it; new content on the layer drops it. Slides come back without running their actions (the navigation position goes back to them); videos and audio start again from their in point; what was deleted since is left out. `conflict` when the layer is not empty or has nothing kept |
| `clearAll` | | every layer |
| `clearGroup` | `id` | runs a clear group's targets |
| `setLook` | `look` (ID or `null` = every layer everywhere) | The choice (also a slide's look action) is kept on the box: after a restart that look is live again, `null` included; a look deleted since starts as every layer. Before any choice: `ShowSettings.startupLook`, else every layer. |
| `triggerMedia` | `asset`, `layer?`, `transition?` | an image or video goes to the media layer, a foreground video to the slide layer (`layer`: `media` / `slide`; omitted = the bin item's layer), with the display and playback settings of the first bin item holding the asset. Triggering the video already playing there follows its retrigger setting (`automatic`: keeps playing unless it ended; `always`: restarts; `never`: ignored). An audio file goes to the audio layer (`layer` omitted or `audio`), cross-fading with what played there |
| `setScreensEnabled` | `role` (`audience` / `stage`), `enabled` | switches every screen of that role on or off. A disabled screen keeps its outputs running and sends black (transparent on screens with alpha). Layers stay live underneath |
| `identifyScreens` | `enabled` | draws a large label (screen name, role, size, rate, outputs) over every running screen, above everything, until turned off or for 60 s. Shown in `state.identify` |
| `setTestPattern` | `screen`, `pattern` (`null` = off) | replaces the screen's picture with a test pattern: `{"type":"colorBars"}` (75 % SMPTE-style), `grid` (grid, circle, centre cross, 93 % / 90 % safe areas), `gradient` (ramps), `{"type":"solid","color":{r,g,b,a}}`, `alphaChecker` (opaque / transparent squares and alpha ramps, for key outputs), `motion` (a bar crossing once a second and a binary frame counter, new every frame). Shown in `state.screens[].testPattern`; not stored |
| `setOption` | `continuousPlaylist?: bool` | show options; only the fields given change. Not persisted: a restart goes back to the defaults |
| `setClockFormat` | `use24Hour?: bool`, `seconds?: bool` | the box-wide clock format (`state.clockFormat`); only the fields given change. Clock data links and clock message tokens that don't set `use24Hour` follow it, and a short time gets seconds with `seconds`. Kept on the box across restarts (`machine/clock-format.json`) |
| `subscribePreview` | `screen`, `fps` (≤ 15), `width` (≤ 1920) | WebSocket only, see [Live preview](#live-preview) |
| `unsubscribePreview` | `screen` (ID or `null` = all) | WebSocket only |
| `prefetchThumbnails` | `presentation`, `width?` | warms the thumbnail cache |
| `reloadData` | | rereads the data folder and sends `documentChanged`; changed screens and output bindings are applied live |
| `timerStart`, `timerStop`, `timerReset` | `timer` | start / resume (an expired timer starts over), pause, back to the configuration (stopped) |
| `timerSet` | `timer`, `seconds` **or** `timeOfDay` | sets the current value (not stored); `timeOfDay` (seconds after local midnight): a countdown-to-time timer counts to it, any other timer gets the seconds until it |
| `timerAdjust` | `timer`, `deltaSeconds` | adds (or subtracts) seconds, in any state |
| `propShow`, `propHide`, `propToggle` | `prop` | props stack on the props layer, each dissolving with its own transition (else the layer default) |
| `triggerMacro` | `macro` | runs a macro's enabled actions in order, as a slide's macro action does (media actions go to their layer, nested macros at most 4 deep, missing targets skipped and counted in `state.diagnostics.skippedActions`); `notFound` for an unknown macro |
| `messageShow` | `message`, `tokens?: [{name, value}]` | shows a message with token values (defaults for the rest); showing one that is up brings it to the top with the new values |
| `messageHide` | `message?` | hides one message, or every message |
| `setStageLayout` | `screen`, `layout` (`null` = drop the switch) | switches the layout a stage screen shows until the next look change (not stored). See [Stage display](#stage-display) |
| `stageMessage` | `text`, `flash?: bool` | a message to the performers on every stage screen (never on audience screens); `flash` flashes it for 4 s |
| `stageMessageClear` | | takes the stage message down |
| `mediaPlay`, `mediaPause`, `mediaToggle`, `mediaRestart`, `mediaStop` | `layer?` | transport of a video or the audio layer (see below); `conflict` when nothing is live |
| `mediaSetLoop` | `loop: bool`, `layer?` | loop on or off for what plays (`state.transport.loop`): on, it plays again and again; off, it plays to its out point and ends (its end behaviour applies). It goes on from where it is, paused or not; a video that ended plays again. `conflict` when nothing plays |
| `audioNext`, `audioPrev` | | the next / previous item of the audio playlist playing (`audioPrev` restarts the item once it has played 3 s) |
| `setAudioOptions` | `shuffle?`, `repeat?` | audio playlist options (not stored) |
| `audioInput` | `input`, `on?`, `levelDb?` | turns an audio input on or off and / or sets its level, dB (−96 … +12), as an audio input action; `notFound` for an unknown input (see [Audio inputs](#audio-inputs)) |
| `setVolume` | `target` (`master` / `layer` / `output` / `audioInputs`: every audio input's fader), `layer?`, `output?`, `db` | a level, dB (−96 … +12). `layer`: `audio`, `media` (the background video's sound), `slide` (a foreground video's and the live slide's video elements') or `videoInput` (the live source's sound); `output`: an output binding ID (its embedded audio). Not stored |
| `setMute` | `target`, `layer?`, `output?`, `muted` | mutes the master bus, a layer's sound or an output's embedded audio |
| `playTestTone` | `frequency?` (Hz, default 1000), `seconds?` (default 2, ≤ 30) | a −18 dBFS sine on the master bus |
| `mediaSeek`, `mediaSkip` | `seconds`, `layer?` | jump to a position (from the in point) / by ± seconds |
| `triggerVideoInput` | `input` | puts a logical video input live through this box's `InputBinding` (see Live sources); `notFound` for an unknown input, `conflict` for one not bound here (or bound to a capture device) |
| `triggerLiveSource` | `source` (`HOST (name)` from `GET /sources`, or `ip:port`; an OMT source `omt:HOST (name)` / `omt:host:port`), `transition?` | puts a live network source on the video-input layer (see [Live sources](#live-sources)) |
| `setTransitionOverride` | `layer`, `transition` (`null` = back to the show default) | replaces a visual layer's default transition until set back (not stored) |

**Media transport.** Transport commands act on the video of `layer` (`media` = background, `slide` = foreground video), on the audio layer (`audio`) or, without `layer`, on `state.transport`: the foreground video when one is up, else the background video, else the audio layer. `mediaPlay` on a video that ended plays it again from the start; `mediaStop` clears its layer (dissolving over the video's fade-out when it has one). Positions count from the start of the played range (the trigger's in point); `state.transport.position` is refreshed at most 4 times a second while a video plays, so a scrub bar should advance on the local clock in between.

<a id="audio"></a>**Audio.** Everything audible is mixed at 48 kHz into one master bus: the background video's soundtrack, a foreground video's soundtrack, the live slide's video elements (on the slide layer's level, each at its fill's `audio`), the sound of the live source on the video-input layer (on the `videoInput` layer level; resampled to 48 kHz with drift correction and paired with its pictures by timecode: within a frame of them, later by a sound card's latency) and the audio layer, each at its trigger's level and channel routing (`AudioSettings`) and its layer's level (`setVolume`). The bus plays on the machine's audio device (`PUT /api/v1/audio-device`) and is embedded into every IDN output whose binding has `embedAudio`, with the same timecodes as the video. Without a usable device a null output keeps the audio clock running (`state.audio.outputState` `null` / `error`). A video with sound follows its sound (the audio clock is the video's clock), so picture and sound stay within a frame of each other across loops, seeks and pauses. The audio layer plays one file at a time; a new one cross-fades with the old (its fade-in, else the show's default media fade). Items of an **audio playlist** play one after another (in a shuffled order with `shuffle`; starting over after the last with `repeat`); `state.audio.playlist` names the item playing. **Meters:** `{"type":"audioLevels","levels":[-12,-14],"xruns":0}` messages carry the master bus peak per channel (dBFS, whole dB, `-60` = silence) at most 10 times a second, only while a value changes; `inputs: [{id, levels}]` the audio inputs' meters (each captured channel, before the input's level), for the inputs whose device runs.

<a id="audio-inputs"></a>**Audio inputs.** A live audio input mixes a capture device of the server's machine (a microphone, a sound card's inputs, a desk's USB feed, a virtual sound card) into the master bus, so it goes wherever the bus goes (the sound card, IDN outputs that embed audio, recordings and streams). Each input is a box document (`portable/audioInput`) with this machine's device in its binding (`machine/audioInputBinding`), edited through `/api/v1/audio-inputs` (Oriel: Settings ▸ Audio ▸ Audio inputs). Capture is IDN's (`idn-audio`: ALSA on Linux, PipeWire and PulseAudio through their ALSA devices; WASAPI on Windows), at 48 kHz with the device's clock drift corrected. A bound input's device is kept open whether the input is on or off (its meter shows before it is turned on); `state.audio.inputs` gives each input's `on`, `levelDb` and `device`: `unbound`, `starting`, `running`, `failing` (recent errors, with `detail`) or `missing` (not there, unplugged, or held by another program, with `detail`: no crash, tried again every 2 s, and back on its own when it returns). The `audioInput` command and audio input actions turn an input on or off and set its level (the document's level until one is set); it plays in the `audioInputs` group (its fader: `setVolume` / `setMute` with `target: "audioInputs"`) with its document's mute and channel routes, faded in and out over 50 ms. **It stays on** until an action or command turns it off, or the audio layer is cleared (`clearAll`, `clearLayer audio`, a clear group or clear action whose targets include the audio layer or everything), as an audio cue does; a clear also forgets the levels actions gave, and `restoreLayer audio` doesn't turn inputs on again. **Clears skip an input whose mode is On**: it keeps playing (at the level it had) until an action or command turns it off (Oriel: its button); inputs in mode Off that actions turned on stop on clears. Delayed audio input actions wait and are cancelled like every other action. **Latency** from the microphone to a sound card's output is about 50 ms (the device's period, under 3 ms; the bus's 10 ms period and 15 ms of cushion on top of it, so a capture held up on a busy machine leaves no gap; the bus's output buffer), about 30 ms into the bus (the server test measures it on the null output): right for a stream or a recording, not for sound in the room. IDN sources are not offered as audio inputs: a live source's sound plays with it on the video-input layer.

<a id="transitions"></a>**Transitions.** A layer change plays the most specific transition set: the command's `transition` → the slide's → the presentation's (slide layer) or the media trigger's own (media layer) → the layer's `setTransitionOverride` → the show default per layer (`ShowSettings.defaultTransitions`; built in: 0.5 s dissolve). A `Transition` is `{kind, duration?, easing?}`. Rendered kinds: `cut`, `dissolve`, `push {direction}` (both sides move in `direction`), `slide {direction}` (the new content slides in over the old, which stays), `wipe {direction}` (a hard edge moving in `direction` reveals the new content; a diagonal grows from the opposite corner, `center` opens a box from the middle) and `zoom {direction?: "in" | "out"}` (scales about the centre while cross-fading). Directions are `left`, `right`, `up`, `down`, `upLeft`, `upRight`, `downLeft`, `downRight`, `center` (push and slide treat `center` as `left`). `easing`: `linear` (default), `easeIn`, `easeOut`, `easeInOut` (cubic). Vendor and unknown kinds (and fade-through-colour for now) play as a dissolve of the same length; servers before batch 8 read the new kinds as unknown (a dissolve) and ignore `easing`. Dissolves blend in linear light; push, slide and wipe never overlap their two sides (a transparent slide never shows the other through it); every kind applies to every visual layer (media, slide, announcements, props, messages). Triggering again mid-transition starts the next one from the picture on screen. Making a look live plays the look's own `transition` (any of these kinds, with its easing) on the layers whose picture it changes (none: a cut; see [Looks](#looks)). Content that changes otherwise (an edit of the live slide, a reload) cuts. `state.transitions` lists transitions in progress as of each state (progress is not streamed).

<a id="timers"></a>**Timers.** Kinds: `countdown` (`seconds`), `countdownToTime` (`secondsAfterMidnight` read with its `period`: `am` / `pm` turn a 12-hour value into 24-hour; counts to the next occurrence, tomorrow's when the time has passed; while stopped it shows the time left from now), `elapsed` (`start`, optional `end`). States: `stopped`, `running`, `paused`, `overrun` (a countdown with `allowOverrun` below zero, still counting), `expired` (holds 0, or `end`). `state.timers[]` carries `{id, name, kind, allowOverrun, state, currentSeconds, display, warningSeconds}` (`display` in the default `h:mm:ss` format, hours hidden while zero; countdowns round up, elapsed timers down; `warningSeconds`: the timer document's "turn amber with this much time left", `null` = none). A change of a timer's state is broadcast at once (within 0.2 s of expiry); while a timer counts, `{"type":"timerTick","timers":[{id, state, currentSeconds, display}]}` messages carry the values of the counting timers once a second (not more often); a stopped `countdownToTime` timer counts too (its value follows the clock). Set and adjust values are kept within ±99 hours. Adjusting a stopped `countdownToTime` timer moves its target, so it keeps following the clock.

<a id="actions"></a>**Slide actions.** Triggering a slide (`triggerSlide`, `next` / `prev`, a playlist item) applies its media, then runs its other enabled actions in list order: timer (start / stop / reset / restart / set / adjust), message (show with token values / hide), prop (show / hide), look, clear layer, clear group, stage layout (recorded in `state.stageLayouts`: the stage screens switch to it until the next look change), macro (its actions, nested at most 4 deep), video input, and:

| `kind.type` | Fields | Does |
|---|---|---|
| `slideDestination` | `target`: `all` (default) or `stageOnly` | where slides go from now on (`state.slideDestination`): `stageOnly` keeps the slide live for the stage screens, the audience screens leave the slide layer out (a foreground video too) until a `slideDestination` with `all` |
| `mediaPlaylist` | `bin` (link to a media bin: Oriel's media playlists), `item?` (a bin item's ID; none, or one no longer in the bin = the bin's first enabled item) | puts the item on its layer with the item's settings, as a media action |
| `audioPlaylist` | `playlist` (link to an audio playlist), `item?` (none, or one no longer in it = its first enabled audio item) | plays the playlist on the audio layer from the item (`state.audio.playlist`), as `triggerPlaylistItem` |
| `communication` | `protocol`: `tcp` (default), `udp` or `http`; `address`: `host:port`, or an `http://` / `https://` URL; `message`; `method`: `GET` (default), `POST`, `PUT` | sends a message to another device: one UDP datagram, or a TCP connection (connect, send, close) with the message's bytes (`\r`, `\n`, `\t`, `\0`, `\\`, `\xHH` stand for those bytes), or an HTTP request with the message as its body (no redirects followed). Sent from the server, off the show, one command's actions one after the other in list order, each taking 3 s at most in all (name lookup, connecting to each address, sending, an HTTP answer: a device that doesn't answer holds the actions after it up 3 s at most), TCP and UDP trying each address the host resolves to; never retried; a failure is a warning `notice` naming `host:port` or `scheme://host:port` only. A UDP message is at most 65507 bytes. **Never this machine**: an address of the server's own machine (`localhost`, loopback, unspecified, any IPv4-mapped or odd numeric form, with an IPv6 zone or without (`::1%lo`, `[::1%25lo]`: the host is checked both whole and up to its first `%`, either being this machine's refuses it, so `127.0.0.1%lo`, `127.1%lo`, `localhost%eth0` and `a%b.localhost` are this machine), its interfaces' addresses; a link-local address only when one of its interfaces has it) is refused when saved (`400`) and when sent (every address a name resolves to). An HTTP action's address is an `http://` or `https://` URL: another scheme (`ws://`, `ftp://`) or none (`cam.local/cue`) is refused when saved (`400`; `http://` alone is an action still to fill in, skipped). An HTTP address is read as HTTP clients read it: the host follows the last `@` of the part before the first `/`, `?`, `#` or `\` (an `@` in a path or query is the path's or query's); one that programs would read differently (a `\` there, a port that isn't a number with an `@` after it: a user name or password holding `/`, `?`, `#` or `@` must use % escapes) is refused (`400`), and so is a port that isn't a number from 0 to 65535 (an empty one, `host:`, is none). A TCP or UDP address is read as the system's name lookup reads it: `ip:port` or `[v6]:port`, else the host is what comes before the **last** `:` (`::1:9000` is `::1`, refused); one without a host (`:9000`), without a port or with one that isn't 0–65535, a URL, a host holding a space, `[`, `]`, `@`, `/`, `\`, `?` or `#`, or a host holding `:` that isn't an IPv6 address (`admin:secret:9000`) is refused (`400`; the message shows no more of the address than `host:port` as read, an unreadable one not at all). An action of a protocol a newer version added (read as `unknown`, never sent) is refused only when a host read from its address (as `host:port` or as a URL) is this machine. Whoever may edit the macro or the presentation adds or changes one. Without an address, or with a scheme and no host yet (`http://`, as Oriel's Add Action starts an HTTP one; Oriel converts or clears the address when the protocol changes), it is saved, and skipped when it runs (counted in `skippedActions`, no notice) |
| `audioInput` | `input` (link to an audio input), `on?` (`true` on, `false` off; absent = left as it is), `levelDb?` (its level from now on; absent = left as it is) | turns a live audio input of the server's machine on or off and / or sets its level ([Audio inputs](#audio-inputs)); neither field: nothing (skipped). An input turned on stays on until an action turns it off or the audio layer is cleared (an input whose mode is On: until an action turns it off) |
| `capture` | `operation` (required: an action without one, or one this version doesn't know, does nothing and is refused when saved): `{type: "startRecording"}`, `stopRecording`, `startStream {target?}`, `stopStream {target?}` (a stream target's ID; none = every saved target), `stopAll` | Record / Stream ([Recording and streaming](#recording-and-streaming)) with their settings; a failure (already recording, no encoder, …) is a warning `notice` |

Disabled actions are skipped; kinds the server cannot run (trigger, unsupported or unknown imported kinds) and actions whose target is missing are skipped and counted in `state.diagnostics.skippedActions`. An action's `delay` (seconds) makes it run that long after its slide is triggered or its macro runs (a slide's own media with a delay is left out of the trigger and comes with its delay). A slide's delayed actions are cancelled when another slide (or the same one again) is triggered on its layer (slide or announcements) or a command clears that layer (`clearLayer`, a clear group, `clearAll`); a macro's only by `clearAll`. Edits (`addSlideAction`, `setSlideAction`, and a whole slide's actions in `addSlide`, `replaceSlide` and `addSection`), a new presentation's `document` (`POST /api/v1/presentations`) and macros check actions the same way (delay 0–3600 s; a communication address at most 2048 characters, never this machine, and message at most 64 KiB (UDP: 65507 bytes); a capture action's operation; a stream target ID 1–128 characters): `400` otherwise. **Only new or changed actions are checked**: an action the document being written already stores as it is (its ID aside, so `duplicateSlide`'s copies pass) is kept even when it fails a check added later (an address of this machine saved before that check, a delay out of range from an older import), so editing, duplicating, theming (`applyTheme`, `linkTheme`, …) and moving slides never refuse what was there. "Stores" means the document's current copy or one of its earlier stored copies on the Codex box: its kept [history](#version-history) versions (presentations and playlists), a theme's or macro's last 20 copies (kept for this only: see [Version history](#version-history)) and its trash entries (read only when an action fails a check, newest first, up to the first copy holding the action). So a slide, section or presentation recreated as it was (an undo of `deleteSlide` or `deleteSection`, an undo of a delete by `POST /api/v1/presentations` with the document and its ID, a macro posted back with its ID, a trash restore, which recreates the document as it was stored) comes back, after a restart too; so do an undo of a theme template slide's delete and a macro `PUT` back to an earlier version (Oriel's undo of a macro edit), from their copies, and a macro deleted and posted back with its ID (its trash entry). A copy in another document doesn't count, and the same document posted under a new ID is new. A package's (or a ProPresenter import's) presentation or macro isn't left out for one bad action: each new or changed action that fails is tidied (a delay clamped into 0–3600 s; a TCP or UDP address that can't be read as `host:port`, or an HTTP one that isn't an `http://` or `https://` URL, cleared, the action and its message kept; an action to this machine, an HTTP one whose address can't be read one way, or one of an unknown capture operation left out) and the document listed in `PackageImported.tidied` with what changed, once it is added or replaced (not when it is left out or the same as the collection's).

**Navigation.** `next` and `prev` walk the live presentation in its **play order** and skip disabled slides. The play order is the arrangement of the playlist item the slide was triggered from (`setItem {arrangement}`), else the presentation's selected arrangement (`setArrangements {selected}`), else document order: repeated sections play again, sections the arrangement leaves out are skipped (an arrangement that plays nothing counts as document order). The server remembers which occurrence of a repeated slide is live; `triggerSlide` takes the slide's first occurrence at or after the current position in the same presentation and playlist item (wrapping), else its first one, so clicking a chorus after the second verse continues with the second chorus; with `step` (0-based place in the play order) it takes exactly that occurrence (ignored when that step holds another slide, e.g. after an edit). Every `SlidePosition` (`state.layers.slide`, `.announcements`, `state.cursor`) carries its `step` (absent when the slide isn't in the play order, or was deleted while live; in document order it equals `slideIndex`), so a client can mark the live occurrence, not every copy of the slide. A slide the arrangement leaves out (triggered by hand) sits just before the first entry that comes after it in document order: `next` goes there, `prev` to the entry before. If the slide was triggered from a playlist (`playlistItem`, or `triggerPlaylistItem`), `next` past the last slide moves on to the first enabled slide of the next enabled presentation item in that playlist, unless the `continuousPlaylist` option is off (`setOption`): then `next` stops at the last slide. Headers, placeholders and media items are skipped. `prev` before the first slide goes to the *last* enabled slide of the previous presentation item. `state.cursor` always shows what `next` would trigger, or `null` when there is nothing left.

Every command also works as `POST /api/v1/commands` with the same JSON, which suits Stream Deck and Companion buttons:

```sh
curl -X POST http://booth:5555/api/v1/commands -H "Authorization: Bearer $TOKEN" \
     -H 'Content-Type: application/json' -d '{"type":"next"}'
# {"ok":true,"revision":42}
```

### ShowState

```jsonc
{
  "layers": {
    "videoInput": {"name": "Cam 1", "source": "BOOTH (Cam 1)"},  // or null; status in sourcesChanged
    "media": {"asset": "…", "name": "Clouds", "kind": "video", "online": true,
              "playback": {"state": "playing", "position": 12.25, "duration": 30.0, "loop": true,
                           "rate": 1.0, "hw": true}},  // stills: playing, 0, null
    "foreground": null,                       // a foreground video on the slide layer
    "slide": {"presentation": "…", "presentationName": "Morning Light", "slide": "…", "slideIndex": 3,
              "section": "…", "sectionName": "Chorus", "playlist": {"playlist": "…", "item": "…"},
              "step": 5},                     // place in the play order (the second chorus)
    "announcements": null,
    "props": [{"prop": "…", "name": "Logo"}],  // in the order shown; later ones on top
    "messages": [{"message": "…", "name": "Nursery", "text": "Parent of A42, please come",
                  "tokens": [{"name": "child", "value": "A42"}], "visible": true}],  // the last one is drawn
    "audio": {"asset": "…", "name": "Prelude", "kind": "audio", "online": true,
              "playback": {"state": "playing", "position": 31.5, "duration": 184.2, "loop": false,
                           "rate": 1.0, "hw": false}}   // the audio layer
  },
  "activeLook": "…",                          // null = every layer on every screen
  "slideDestination": "all",                  // "stageOnly" after a slide destination action
  "transitions": [{"layer": "slide", "kind": {"type": "dissolve"}, "progress": 0.1, "duration": 0.5}],
  "transport": {"layer": "media", "asset": "…", "name": "Clouds", "state": "playing", "position": 12.25,
                "duration": 30.0, "loop": true, "rate": 1.0, "hw": true},  // videos first, else the audio layer
  "timers": [{"id": "…", "name": "Countdown", "kind": {"type": "countdown", "seconds": 300},
              "allowOverrun": false, "state": "running", "currentSeconds": 287.25, "display": "04:48"}],
  "stageLayouts": [{"screen": null, "layout": "…"}],   // switched by stage layout actions / setStageLayout until the next look change
  "stageScreens": [{"screen": "…", "name": "Stage", "layout": "…", "layoutName": "Current / Next"}],
                                                       // every stage screen and the layout it shows (null = built-in)
  "stageMessage": {"text": "Wrap up", "flash": true}, // null = none
  "screens": [{"id": "…", "name": "Audience", "role": "audience", "enabled": true, "width": 1920, "height": 1080,
               "frameRate": {"num": 30, "den": 1}, "measuredFps": 30.0, "lastRenderMs": 12.5,
               "testPattern": null,                    // setTestPattern
               "outputs": [{"name": "IDN: Audience", "kind": "idn", "origin": "binding", "binding": "…",
                            "width": 1920, "height": 1080, "frameRate": {"num": 30, "den": 1}, "delayFrames": 0,
                            "status": "ok", "detail": null, "framesSent": 9000, "framesDropped": 0, "errors": 0,
                            "embedAudio": true, "audioDb": 0.0, "audioMuted": false}]}],
                                                       // running (enabled) screens only
  "screensEnabled": {"audience": true, "stage": true},    // setScreensEnabled
  "identify": false,                                      // identifyScreens
  "options": {"continuousPlaylist": true},                // setOption
  "clockFormat": {"use24Hour": false, "seconds": false},  // setClockFormat
  "displays": [{"id": "HDMI-A-1", "index": 0, "name": "Example Monitor", "connected": true,
                "modes": [{"width": 1920, "height": 1080, "refreshMhz": 60000}],
                "preferred": {"width": 1920, "height": 1080, "refreshMhz": 60000}, "boundTo": ["…"]}],
  "cursor": {"presentation": "…", "slideIndex": 4, …},     // what `next` would trigger
  "build": {"layer": "slide", "presentation": "…", "slide": "…", "step": 1, "steps": 3},
                                                          // the live slide's object builds (null: none)
  "captions": {"enabled": true, "status": "running",      // off / starting / downloading / running / error
               "detail": null, "progress": null,          // why / what it waits for; download %
               "downloaded": null, "downloadSize": null,  // download bytes so far / size (if known)
               "model": "base.en", "device": "CPU (6 threads)", "load": 0.34,
               "gpu": false, "note": null,                // on a GPU now; why not on the one chosen
               "lines": [{"line": 4, "text": "Welcome, everyone.", "final": false}]},
                                                          // live captions (see Live captions)
  "restorableLayers": ["slide"],                          // empty layers restoreLayer can bring back
  "diagnostics": {"fontSubstitutions": 1, "fontMisses": 0, "missingMedia": 0, "unsupported": 2,
                  "notes": 0, "loadIssues": 0, "skippedActions": 0},
  "audio": {"device": "hw:1,0", "outputState": "ok", "detail": null,   // null / error: null output
            "masterDb": 0.0, "muted": false, "levels": [-12, -14], "xruns": 0,
            "layers": {"audio": {"db": 0.0, "muted": false}, "media": {"db": 0.0, "muted": false},
                       "slide": {"db": 0.0, "muted": false}, "videoInput": {"db": 0.0, "muted": false},
                       "audioInputs": {"db": 0.0, "muted": false}},
            "shuffle": false, "repeat": false, "playlist": {"playlist": "…", "item": "…"},
            "inputs": [{"id": "…", "on": true, "levelDb": -6.0, "device": "running"}]}
}
```

## Screen configuration

The server is headless: screens and their outputs are set up through the API (the control app's Screen Configuration dialog). Changes are saved and applied **live**: no restart, and screens and outputs that a change does not touch keep running without dropping a frame.

- **Documents.** A screen is a portable `Screen` (`portable/screen/<id>.json`): `name`, `kind` (`{"type":"audience"}` / `{"type":"stage"}`), `size` (whole, even pixels, each side 64–8192, at most 7680 × 4320 in all), `frameRate` (rational, 1–120 fps: 24000/1001, 24, 25, 30000/1001, 30, 50, 60000/1001, 60), `alpha` (`opaque` / `straight` / `premultiplied`), `background` (colour; transparent = none), `enabled` (a disabled screen keeps its settings but does not run), `sortKey`. An output is a machine-local `OutputBinding` (`machine/outputBinding/<id>.json`): `screen`, `name`, `transport` (`{"type":"idn","sourceName":"…","groups":[…]}` for an IDN Open Protocol output, compatible with NDI®; `{"type":"omt","name":"…"}` for an OMT (Open Media Transport) source `HOST (name)`, with alpha and `embedAudio` like IDN (names unique among the OMT outputs); `{"type":"display","selector":{"connector":"HDMI-A-1","name":"…"},"mode":{"width":1920,"height":1080,"refreshMhz":60000}}` shows the screen full screen on an attached display (see below); `sdi` is not supported yet; `{"type":"placeholder"}` holds the slot of an output whose hardware isn't there yet), `enabled`, `resolutionOverride` / `frameRateOverride` (absent = follow the screen), `alphaOverride`, `videoDelay` (0–30 frames), `target` (`full`, or `fill` / `key` for a Fill/Key pair, see below), `tile` / `region` (the part of the screen it shows, see Screen layouts below). Fields at their default are omitted, as everywhere in the model.
- **Colour correction and corner pin** (`Screen.color`, `Screen.cornerPin`; capability `screenAdjust`) adjust the screen's whole picture after compositing and before it goes to any output (IDN, displays, PNG), so every output of the screen gets them. `color` is `{brightness (−1…1, 0), contrast (0…2, 1), gamma (0.1…4, 1), saturation (0…2, 1), red, green, blue (gains 0…2, 1), blackLevel (−0.5…0.5, 0)}`, applied to the sRGB-encoded straight colour in the order gains, saturation (Rec. 709 luma), contrast about mid grey, brightness, black level (`b + c·(1−b)`), clamp, gamma (`c^(1/gamma)`); alpha is never changed. `cornerPin` is `{enabled, topLeft, topRight, bottomRight, bottomLeft}`, each `{x, y}` in screen pixels, **positive = away from the screen's centre**: the picture is warped in perspective to the quad the moved corners make; outside it the output is black (opaque screens) or transparent (screens with alpha). Offsets are at most the screen's width / height and, while enabled, the corners must make a convex shape (`400` with `field` `color.<name>`, `cornerPin.<corner>` or `cornerPin`). Defaults are not stored; settings that change nothing cost nothing (frames bit for bit as without them). Change them with the full `PUT /screens/{id}` or with the narrow `PUT /screens/{id}/color` / `/corner-pin` (no `If-Match`: meant for sliders); either way the next frame has them and no output restarts.
- **Create** with `POST` and a partial document: the server fills in the ID and defaults (a screen gets "Screen N", 1920 × 1080 at 30 fps, opaque, last in order; an output's `name` defaults to its source name).
- **Optimistic concurrency.** Every entry carries a `revision` (a content hash; also the `ETag`). Send it back as `If-Match: "<revision>"` with `PUT` and `DELETE`. If someone changed or deleted the document meanwhile, the answer is `409 conflict` with `current` (the document now, or `null`), so a UI can offer *Reload* or *Overwrite* (resend with `current.revision`). Without `If-Match` the write is unconditional.
- **Validation** happens before anything is written; errors are `400` with `error.field`. IDN source names must be unique among the server's IDN outputs (case-insensitive: receivers list them as `"HOST (name)"`), names non-empty (at most 64 characters).
- **Schema 2 (migration).** Schema-1 documents with the old `ndi` transport (output bindings) or source (input bindings) are read as `idn` with the same fields, in memory, when the server loads its data folder; the files are rewritten only when an operator edits them. A request body with `"schemaVersion": 1` (or none) is migrated the same way.
- **Schema 3 (media library locations).** A document holding a media asset location in the Codex's media library (`{"type": "library", id, sha256}`: a media asset, or a trash entry with one) is written with `"schemaVersion": 3`; every other document stays at 2, so older servers keep reading it. A server before schema 3 refuses (and never overwrites) a schema-3 document, instead of reading the location as unknown and losing it on its next save. A document that no longer holds one is written as 2 again.
- **Persistence** is atomic (temporary file, fsync, rename) and never overwrites a document written by a newer server version (`409`).
- **Deleting a screen** deletes its output bindings and removes it from every look that lists it (`ScreenDeleted` says which). A new screen needs no look changes: a look that does not list a screen shows every layer on it.
- **Screen layouts** (capability `screenLayouts`). `Screen.arrangement` (absent = Single) is `{kind, columns, rows, bezel, overlap, blend}`: `kind` `single` / `mirror` (every output shows the whole screen; the two differ only in intent), `grouped` (the screen spans a grid of displays) or `edgeBlend` (it spans overlapping projectors); `columns`, `rows` 1–8 (1 × 1 unless grouped / edge blend); `bezel` `{x, y}` (grouped: canvas px hidden behind the frames between two tiles, 0–2000); `overlap` `{x, y}` (edge blend: canvas px two neighbours both show, smaller than a tile); `blend` `{gamma (1–3, 2.2), curve (1–4, 2)}`. The screen's `size` is the whole wall: a tile is `(size − (n−1)·gap) / n`, `gap` = bezel or −overlap, at least 16 px (`400`, `field` `arrangement.<name>`). An output's machine-local `tile` (row-major index, `0` = top left) picks the tile it shows: the worker crops it, scales it to the output's size (its `resolutionOverride`, else the tile's size, which `OutputState.width/height` report) and, for edge blend, fades every inner edge over the overlap: at `t` (0 at the tile's edge, 1 at the overlap's far side) the light is `½(2t)^curve` below the middle and `1 − ½(2(1−t))^curve` above, so two neighbours add up to full light, and the sRGB value is multiplied by `light^(1/gamma)`; corners multiply; alpha is untouched. An output's `region` (`{x, y, width, height}` canvas px, inside the screen, at least 16 px) is an explicit crop that wins over the tile's. A `tile` is checked when it is set or changed (`400` `field` `tile`: the screen isn't grouped / edge blend, or has fewer tiles); a screen re-arranged to fewer tiles later leaves that output `unavailable` ("tile 4 is outside the 2×1 arrangement"). A `{"type":"placeholder"}` transport is an output slot without hardware yet: stored, listed with `kind` `placeholder`, `status` `unavailable` and `detail` "No hardware yet", never run. Changing a screen's arrangement or size rebuilds only the outputs whose crop changed.
- **Display outputs** (capability `displays`). `selector.connector` is the `id` of a display in `GET /api/v1/displays` (`selector.name`, the monitor's model, finds it again if it moves to another connector); `mode` is one of that display's `modes` (absent = its preferred mode; a mode it doesn't offer falls back to the preferred one). A display serves one output (`badRequest` on `transport.selector` otherwise; `choose a display` without a selector). The screen is scaled to the mode, letterboxed. A display that isn't plugged in keeps its binding and shows `unavailable` (“HDMI-A-1 is not connected”) until it is plugged back in, then starts by itself. On Linux the server drives the displays directly (kernel mode setting, no desktop); with a desktop session on the same graphics card the output is `unavailable`. `GET /api/v1/output-transports` reports `display` as available with its backend in `status` (not available, "no desktop session", for a Windows server running in session 0 as the default startup task). Name default: the monitor's model, else the connector.
- **Fill/Key pairs** (capability `fillKey`). For a hardware keyer, a screen with alpha is sent as two outputs of that screen: one with `target: "fill"` (the colour over black: straight, i.e. unshaped, or premultiplied, i.e. shaped, when the output's alpha type, its `alphaOverride` else the screen's `alpha`, is `premultiplied`) and one with `target: "key"` (the alpha as a grey picture, white = opaque). Both frames are opaque (no alpha is sent with them) and come from the same frame of the screen at the same tick; each output has its own display (or transport), status, counters and delay (keep the two the same). On displays driven directly (Linux, kernel mode setting) the fill and key of one screen on one graphics card are page-flipped together; two connectors are not guaranteed to scan out in step, so the key can be up to one refresh apart from the fill on a change. An opaque screen's key is solid white. IDN outputs carry alpha themselves (prefer one output with `straight` alpha), but a `key` IDN output is allowed. Output names in the state end with ` (fill)` / ` (key)`. An unknown `target` is `400` with `field` `target`.
- **Status** of each output is in `state.screens[].outputs[]`, matched by `binding` (the output binding ID). An output that cannot run (for example a transport that is not available) keeps its configuration and shows `unavailable` with the reason; `GET /api/v1/output-transports` says up front which transports work on this server.
- **Video delay** keeps up to `videoDelay + 1` frame references per output; memory grows only with frames that actually differ (at most about 8.3 MB per 1080p frame, ≈ 257 MB for 30 frames of constantly changing 1080p).

## Looks

A look (`Look`, a box document like screens) decides per **audience** screen which layers are drawn (`screens[].layers`: a missing field means shown), whether the slide's text is re-rendered through a theme's template slide (`templateOverride`), which mask is drawn on top (`mask`) and how a slide's second language is shown (`language`, batch 16: `auto`, `primary`, `second`, `stacked`, `sideBySide`; see [Dual-language slides](#dual-language)). A screen the look doesn't list shows every layer. Per **stage** screen it sets the screen's theme, the stage layout it shows (`stageScreens: [{screen, layout: {id, name?}}]`, see [Stage display](#stage-display)); a stage screen it doesn't list shows the first stage layout (a screen document has no stage layout of its own). Looks are per box; the stage layouts they name are collection content. Capability `lookEditing`:

- `POST /looks` (partial body), `PUT /looks/{id}` (the whole look, `If-Match`), `POST /looks/{id}/duplicate`, `DELETE /looks/{id}` (`If-Match`). Each answers a `LookEntry` (`201` for create and duplicate, `204` for delete) and sends `documentChanged {kind: "look"}`. Reorder with a `PUT` carrying a new `sortKey` (`GET /looks` is sorted by it).
- **Importing another program's looks** (Oriel's Import ▸ ProPresenter Library…: looks are per server, so the user picks the server and matches each of the program's screens to one of its screens of the same kind, audience to audience and stage to stage, or "not used"; the looks arrive naming this server's screens, with the masks they use, and with the stage layout each of the program's stage screens showed as their stage theme on the matched stage screen). `POST /looks/import` with `LookImport {looks, masks, program?}` compares each with this server's own (`LookImportPreview {items}`, masks first), by the [collision model](#vesper-packages) of every import: `new`, `identical`, `conflict` (its ID with other content) and `sameName` (another look or mask of that name). `POST /looks/import/apply` with the same body plus the choices (`decisions` per item, `conflicts`, `sameName`: `replace`, `keepExisting`, `keepBoth`, with the same defaults) writes them in one change, masks first: `LooksImported {added, replaced, same, kept, keptBoth, skipped, notes, remapped}`. On the way in a column for a screen that isn't one of this server's audience screens is left out, a Theme row (`templateOverride`) whose theme or template slide isn't in the active collection is left empty, a stage theme (`stageScreens`) for a screen that isn't one of this server's stage screens (or a second one for a screen) is left out, a stage theme naming a stage layout the active collection hasn't under its ID takes the collection's stage layout of that name (a package may have merged it into one) or else is left out, and a mask neither imported nor here is dropped (each said in `notes`); a document that fails its checks is `skipped` with the reason. IDs stay the program's (a macro's look action keeps working here); `remapped` lists those that changed (`{from, to}`: a kept-both conflict's copy, a same-name one that replaced or kept the server's), and the looks follow their masks. A kept-both document gets the suffix ` (ProPresenter)` (`program`) or ` (imported)`. Needs the role that may import packages (`PackageSettings.import`, the Codex box's: a show box asks it, admins only while it can't be reached; audited `looks.import`). The stage layouts are collection content and come in the import's package, which Oriel sends after the looks (so its macros can name the looks by their IDs here): Oriel sends a stage theme whose stage layout this server hasn't yet without it, and once the package's stage layouts reached the server's collection, applies the import again for those looks as this server stores them, with their stage themes, `conflicts: "replace"`. The program's **audio inputs** come the same way (`audioInputs`: name, mode, level and channel routes; compared by the same collision model, `sameName` by the input's name; written after the looks, each checked as a create is). Their capture device is the old computer's: Oriel sends a `device` binding in `audioInputBindings` (by the input's ID as sent) only for an input whose device this server has under exactly that name (`GET /audio-input-devices`, its `name` or `description`). An input the import writes, or finds here already (under its ID here), takes it only when it has no device here yet; `noDevice` names the import's inputs left without one (someone picks it in Settings ▸ Audio). The audio input actions of the package follow `remapped` like the look actions.
- Validation (`400` with `field`): a name (unique, case-insensitive, at most 64 characters); entries only for existing audience screens (`screens.N`: a stage screen or an unknown one is refused, unless the stored look already had that very entry), each screen once; a theme override names an existing theme and one of its template slides (`screens.N.templateOverride`); stage themes only for existing stage screens (`stageScreens.N`), each once, naming an existing stage layout (`stageScreens.N.layout`; the server fills in its `name`); `transition` lasts 0–10 s. Entries that change nothing are dropped.
- **Live look.** The live look is a saved look: a saved edit of it changes the screens at once and plays its transition. The box remembers the look the operator made live (`machine/live-look.json`) and makes it live again at the next start (else the show settings' `startupLook`). It can't be deleted (`409`: make another look live first). Slide actions naming a deleted look are skipped (`state.diagnostics.skippedActions`).
- **Transition.** `setLook` (and a slide's look action) plays the look's `transition` on every layer whose picture changes because of the look, using the same transition kinds as layer changes; a look without one cuts. A layer change at the same moment plays its own transition.
- **Masks** (capability `masks`). A `Mask` is a slide (`size` = its canvas; shapes, pictures, text: ordinary elements) drawn over a screen **after all its layers**, scaled to the screen: `mode: "overlay"` (default) draws it as authored; `mode: "keyhole"` shows the screen only through the slide's shapes (their alpha), everywhere else is `color` (default opaque black; a see-through colour cuts the picture out to alpha: with `a: 0` the screen is transparent outside the shapes, which an output with alpha carries); `feather` (canvas px, 0–200) softens the whole mask's edge. A look names one per screen (`screens[].mask`, which must exist). `GET`, `POST /masks`, `GET`, `PUT`, `DELETE /masks/{id}`, `POST …/duplicate` work like looks (`MaskEntry`, `DuplicateLook` body, `documentChanged {kind: "mask"}`). A **stage screen** takes its own mask, `Screen.mask` (set with `PUT /screens/{id}`; `400`, `field: mask`, on an audience screen or for a mask that doesn't exist), drawn over its layout the same way. Deleting a mask that looks or stage screens use is refused (`409`, `current: {looks, screens}`) unless `?detach=true`: they forget it in the same write (`200 MaskDeleted {looks, screens}`). A mask that a look change brings (making a look live, a
saved edit of the live look) plays the look's `transition` (from no mask, to none, or from one
mask to another); other mask changes (an edit of the mask itself, a stage screen's mask) cut.

## Editing content

Presentations and playlists are edited with **id-addressed operations**, not whole-document `PUT`s, so two operators editing different slides never conflict.

```http
POST /api/v1/presentations/{id}/edits
{"clientId": "tab-7f3a", "baseRevision": "9c1e…", "ops": [
  {"type": "setSlideText", "slide": "…", "text": "Morning light\nover the quiet hill", "expectText": "Morning light"},
  {"type": "splitSlide", "slide": "…", "atParagraph": 1}
]}

200 {"revision": "4b7d…", "applied": [ …primitive ops… ], "inverse": [ …ops that undo the batch… ]}
```

- Ops apply to the **current** revision (`baseRevision` is informational). With `If-Match: "<revision>"` the batch applies only when the presentation is still at that revision (else `409 conflict` with `current: {revision}`). A batch is all or nothing. It fails with `409 conflict` only when a target no longer exists or a precondition fails (`expectText`); `current` is an `EditConflict` `{revision, opIndex, slide?, element?, text?}` (for `expectText`: the element's text now). Malformed ops (duplicate IDs, unknown fields) are `400`.
- `applied` lists primitive ops: `duplicateSlide` becomes `addSlide`; `splitSlide` becomes `replaceTextBox` + `addSlide` (+ `setSlideTranslation` when the primary text has a second-language text); `mergeSlides` becomes `replaceTextBox` + `deleteSlide` (+ `setSlideTranslation` before the delete when the second slide's primary text has one); `setTextStyle` with a range becomes `replaceTextBox`; `addSlide` without a slide gets the server-made slide; `setSlideText` without `element` gets the primary text element (or `addElement` + `setSlideText` when the slide has no text).
- `inverse` undoes the batch exactly (only `modifiedAt` differs). Clients keep their own undo stack: undo = send `inverse`; the answer's `inverse` is the redo.
- Patch fields: omitted = unchanged; for model fields that are optional, `null` clears. `after` names the sibling to insert / move after; omitted = first.

| op | fields |
|---|---|
| `setPresentation` | `name?`, `songInfo?`, `scripture?`, `transition?`, `canvasSize?`, `notes?`, `category?`, `language?` (the presentation's own language, see below; `null` clears) |
| `addSection`, `deleteSection`, `moveSection`, `setSection` | `{after?, section}`, `{section}`, `{section, after?}`, `{section, name?, color?, hotkey?, globalGroup?}` |
| `addSlide`, `deleteSlide`, `moveSlide`, `duplicateSlide`, `setSlide` | `{section, after?, slide?}`, `{slide}`, `{slide, toSection, after?}`, `{slide}`, `{slide, label?, enabled?, notes?, transition?, background?, hotkey?, builds?}` (`builds`: the whole build order, see [Object builds](#object-builds)) |
| `setSlideText` | `{slide, element?, text, expectText?}`: plain text, `\n` between paragraphs |
| `splitSlide`, `mergeSlides` | `{slide, atParagraph}` (Insert Slide Break), `{first, second}` |
| `addElement`, `deleteElement`, `reorderElement`, `setElement` | `{slide, element, index?}`, `{slide, element}`, `{slide, element, index}`, `{slide, element, patch}` (name, bounds, rotation, opacity, flip, hidden, locked, aspectLocked, fill, stroke, shadow, feather, scroll, placeholder: the slot role `{slot, accepts?}`, `null` clears it; `visibility`: the whole condition list, `[]` = always shown; `dataLink`: the live data link, `null` clears it) |
| `setTextStyle` | `{slide, element, range?, character?, paragraph?, clear?}`: without `range` the box defaults; `range` is `{start, end}` in Unicode characters of the plain text (`\n` counts one); `clear` lists field names to unset |
| `setTextBox`, `replaceTextBox` | `{slide, element, verticalAlign?, fit?, margins?, outline?, textShadow?, lineMask?}`, `{slide, element, textBox}` |
| `setArrangements` | `{arrangements, selected?}` |
| `applyTheme`, `resetToTheme`, `unlinkTheme`, `replaceSlide` | `{theme, template?, slides?}`, `{slide, element?, properties?}`, `{slides?}`, `{slide}` (see [Themes](#themes)) |
| `addSlideAction`, `removeSlideAction`, `moveSlideAction`, `setSlideAction` | `{slide, after?, action}`, `{slide, action}` (ID), `{slide, action, after?}`, `{slide, action}` (the whole new action; its `id` names the one replaced) |
| `setSlideTranslation` | `{slide, translation}`: the slide's whole second-language layer (`null` removes it; see [Dual-language slides](#dual-language)) |

**Scrolling text** (`Element.scroll`, batch 8): `{enabled?, direction?: "left" | "right" | "up" | "down", speed? (canvas px/s, 120), start?: "auto" | "offscreen" | "onscreen", repeat? (true), gap? (canvas px between copies, ink to ink; 120)}`. The text moves through its box on each screen's clock from when the slide went live (fill, stroke and shadow stay put), clipped to the box and drawn above the slide's other elements; `auto` starts on screen when the text fits the box, else just off it. Thumbnails and `/render` show it still, where it is laid out. Imported scrollers (`ticker` elements) fill it. `setElement` refuses (400) a `speed` outside 0–10000 px/s or a `gap` outside 0–50000 px.

**Video elements** (batch 8; sound batch 11): an element whose enabled media fill (`fill.kind: {type: "media", asset, display?, playback?, audio?}`) is a video asset plays it in its box on the screens from when the slide goes live. On the slide layer it plays with its sound (`audio`: `AudioSettings`, level / mute / routing, omitted = as is; rate 1 only) on the slide layer's level, one player for every screen, the picture following the sound; its sound fades with the slide layer's transition. On props, messages, announcements and a look's template override it plays muted. `playback.repeat` (loop, count, once holding the last frame), `inPoint` (start offset) and `outPoint` apply; `display` fits, fills or stretches it, clipped to the box. Until the video is open (off the render thread), the box shows nothing. Thumbnails and `/render` show no picture for it.

**Stroke styles** (`Stroke.style`): `solid`, `squareDash` (dotted), `shortDash`, `longDash`, `custom` (`pattern`) and, since batch 8, `double` (two lines a third of the width each, a third apart; drawn on rectangles, rounded rectangles and ellipses, solid on other shapes; older servers draw it solid).

**`setSlideText`** (Reflow) edits the given element, else the slide's **primary text element**: the first text element with a text placeholder slot, else the largest text box without a data link. A slide without one gets a new text element in the presentation's prevailing style (the nearest slide's primary text box, emptied). The box keeps `defaultStyle` and `defaultParagraph`. Old and new lines are matched by content: the unchanged lines at the start and at the end keep their paragraphs whole (runs such as superscripts and colours, style, chords); the changed lines between them take, in order, the styles of the old lines they replace (more new lines than old: the last replaced one's, else the neighbouring old paragraph's) and become a single run in the style of that old paragraph's first run.

<a id="dual-language"></a>**Dual-language slides** (batch 16, `model::language`). A slide can carry a second language: `Slide.translation` = `SlideTranslation {language?, texts?, layout?}`, where `language` is a BCP 47 code (`"es"`), `texts` holds `ElementTranslation {element, paragraphs?}` (the second text of a text element of the slide, paragraphs like a text box's; at most 64) and `layout` the slide's preferred `LanguageDisplay` where a screen says `auto` (a parallel Bible passage asks for `sideBySide`). It is a layer beside the elements: templates, linked themes, Reflow's primary text, builds and stage displays keep using the primary text; duplicating a slide or applying a theme keeps each second text with its element (a leftover merged into the template's last text slot takes its second text along). Set it with `setSlideTranslation {slide, translation}` (the whole layer; its inverse is the old layer). **Drawing:** each audience screen's look entry has `language` (`LanguageDisplay`): `auto` (default: the slide's `layout`, else `stacked`), `primary` (as authored), `second` (the second text in the primary's place and style), `stacked` (the second text under the primary, in the same box) or `sideBySide` (the box split in two, primary left, second right; the right half has a stable derived element ID, keeps the element's visibility conditions and builds with it). Stacked and side-by-side second text uses the slide's theme's `secondLanguage` style (`SecondLanguageStyle {sizeScale? (0.8), italic? (true), color? (pale gold), fontFamily?, gap? (24 canvas px)}`; the slide's `templateOrigin` theme, else its presentation's, else the defaults). A look's template override (lower thirds) restyles the text after the second language is added; side by side is drawn stacked there (a template takes one text per slot). Slides without a translation are drawn as before; older servers ignore the fields. <a id="presentation-language"></a>**A presentation's own language** (lane L, 2026-11-26): `Presentation.language` (optional) is the BCP 47 code of the language its text is written in (`"en"`, `"es"`, `"pt-BR"`); absent = not given (older files load without it). `setPresentation {language}` sets it (`null` clears): it is stored in its usual case (`pt_br` → `pt-BR`: language lower case, a 4-letter script title case, a 2-letter region upper case), and a value that is not a language code (a 2–8 letter language subtag, then subtags of 1–8 letters or digits, at most 35 characters) is `400`; a document created with `POST /presentations {document}` has such a value dropped. Imports fill it where the source says: ChordPro `{meta: language xx}`, a Bible passage (its translation's `language`), a PowerPoint deck (`dc:language` in its properties, else the language most of its slides' text is marked with, `a:rPr lang`, by characters); the ProPresenter importer leaves it unset (its documents carry no language). The ChordPro export writes `{meta: language xx}` when it is set. Oriel's Translate dialog takes it first as the source language. A slide's second language stays its own (`SlideTranslation.language`). `SlideTranslation.machine` (`MachineTranslation {engine, model}`) marks a kept machine translation ([Machine translation](#machine-translation)); clients drop it when someone edits the second text.

**`splitSlide`** moves the primary text's paragraphs from `atParagraph` on to a new slide inserted right after, a copy of the slide (same elements, geometry and styling; fresh IDs; no label, hotkey, notes or actions). The primary text's second-language text splits with it, by paragraph (at the same paragraph when both have as many, else in proportion): each slide keeps its part. **`mergeSlides`** appends the second slide's primary paragraphs, and their second-language text, to the first slide's.

**Live.** Editing the live slide (or its presentation) re-renders the screens at once. Thumbnails of edited slides get a new `ETag` (their content hash changed). A live slide that is **deleted** stays on screen until the next trigger or clear; `state.layers.slide` keeps naming it, and the cursor moves to the slide that took its place (`next` goes there).

**Playlist items** (`POST /api/v1/playlists/{id}/edits`, same rules): `addItem {after?, item}` (presentation, `header {name, color}`, media, …), `removeItem {item}`, `moveItem {item, after?}`, `setItem {item, arrangement?, enabled?, name?, color?}` (a header's `name` / `color` are its own).

**Whole documents** (libraries, presentations, playlists and folders) are created, renamed, moved and deleted with the routes in the REST table. Updates, moves and deletes take `If-Match: "<revision>"` (`409` with `current: {revision}` on a mismatch). A library is deleted only when empty. Deletes answer with the deleted documents; sending one back as `{"document": …}` to the create route restores it with its ID (undo). Every write is atomic and never replaces a document written by a newer server version.

### Media bins and global groups

Media bins (`MediaBin`) and global groups (`GlobalGroup`) are collection documents like playlists:
every write goes through the Codex writer (`documentChanged {kind: mediaBin | globalGroup,
collection}`, the change log, deletes into the item trash and restorable with their IDs) and is
forwarded to the Codex from a show box.

- **Bins.** A bin's `folder` is a path (`["Motion"]`); folders are not documents (a folder exists
  while a bin is in it). Order: `after` names a bin of the same folder and browser (media or
  audio); omitted = last on create, `null` = first on update. Moving to another folder without
  `after` puts the bin last there. Names and folder segments follow the content rules (trimmed,
  1–200 characters, no control characters); folders nest at most 8 deep.
- **Bin items** (`POST /api/v1/media-bins/{id}/edits`, the playlist rules): `addItem {after?,
  item: MediaBinItem {id, name?, enabled?, trigger: {asset, layer, …}}}` (the asset must be in
  the collection: `400`), `removeItem {item}`, `moveItem {item, after?}`, `setItem {item,
  enabled?, name?}` (`name: null` = the media's name). The answer has `applied` and `inverse`.
  A watched folder's bin refuses item edits (`400`): its items follow the folder.
- **Global groups**: `name`, `color`, `hotkey`, order. Sections linked to a group keep their own
  name and colour (their snapshot); editing or deleting the group doesn't rewrite songs.
- **Bin playlists** are playlists with `purpose: media` (or `audio`): the playlist routes.

## Live sources

Network video sources (IDN Open Protocol, compatible with NDI®, and OMT) shown on the
**video-input layer**, the bottom one (plan in `docs/LIVE-SOURCES-PLAN.md`, OMT in
`docs/OMT-PLAN.md`). Sources are per box, not in a collection.

- **OMT sources** are named `omt:` + the OMT name or address (`omt:STUDIO (Program)`,
  `omt:192.0.2.10:6400`; `omt://host:port` is taken as it is) wherever a source is named by a
  string: `triggerLiveSource`, a live fill's `source`, the thumbnail's `source`. They are listed
  with `omt: true` (mDNS lookups every 5 s; one missing from two lookups drops off; a site's
  discovery server lists IDN sources only). Pictures, alpha (straight, or premultiplied when the
  sender marks it), sound, status and thumbnails work as for IDN sources; a thumbnail proxy asks
  the source for previews (an eighth of each side; one picture in 15 kept), and a source without
  them sends its whole pictures. An OMT output whose alpha type is `premultiplied` sends its
  colour premultiplied and says so. An `InputBinding` source `{type: "omt",
  name}` binds a logical input to one.

- `GET /sources` → `{ sources: LiveSource[] }`: every source on the network (mDNS; while this
  box is enrolled in another server's site that site's discovery server's, and the cameras and others that only announce themselves on the local
  network: `outside`, received without the site's encryption; IDN devices of no site or another
  one aren't listed, as the site's inputs refuse them) and every source received by address. `LiveSource`: `name` (`HOST (name)`), `address?`, `idn` (an IDN device,
  else another compatible sender), `omt?` (an OMT source), `outside?`, `listed` (on the network now), `status` (`idle`,
  `connecting`, `live`, `lost`, `unsupported`), `width?`, `height?`, `frameRate?`, `message?`
  (why lost or unsupported). The registry starts on the first request.
- `sourcesChanged {sources}` on the WebSocket: the whole list after every change (a source
  appears or goes, a status or picture size changes).
- `GET /sources/thumbnail?source=…&w=…` (w 16–640, default 320): the newest picture as JPEG;
  `204` while it connects. A source not in use is read through its low-bandwidth stream, one
  picture in 15, until no thumbnail was asked for 10 s. Poll it every few seconds.
- `triggerLiveSource {source, transition?}` puts a source live; `clearLayer videoInput`,
  `clearAll`, clear groups and `restoreLayer videoInput` work as for media; looks hide it with
  `layers.videoInput: false`. `state.layers.videoInput` is `{input?, name, source}`.
- One receiver per source in use, shared by every screen, asking for pictures no larger than
  the largest screen. Screens draw its newest picture at their own rate. A lost source keeps
  reconnecting; its last picture holds 3 s, then the layer draws nothing until pictures come
  back.
- `triggerVideoInput {input}`: a logical input (`VideoInput` document of this box) goes live
  through its `InputBinding` (`source: {type: "idn", sourceName}` or `{type: "omt", name}`); the state's `input` and
  `name` (the input's name) are set. Playlist video-input items and slide video-input actions
  do the same with their display settings and transition.
- **Logical inputs and their bindings:** `GET /video-inputs` → `VideoInputEntry[]` (in order):
  the `VideoInput` (`id`, `name`, `sortKey`, `color?`, `alpha`, `audio`) plus `source?` (this
  box's binding, `{type: "idn", sourceName}` or `{type: "omt", name}`; absent = not bound here) and a `revision` of
  both. `POST /video-inputs` (partial; no name → "Camera N"; `source?`) → `201`; `GET`, `PUT`
  (the whole input plus `source`, absent or `null` unbinds; `If-Match`), `DELETE` (the input
  and its binding; `If-Match`) `/video-inputs/{id}`. Names 1–64 characters (trimmed), a
  source 1–512. `documentChanged {kind: "videoInput" | "inputBinding"}`. A live input follows
  a new binding at once and leaves the layer when unbound or deleted; uses of a deleted input
  (playlist items, fills) answer `notFound` when triggered. Visibility conditions "video
  input X is live" follow the layer (the input put live, or an input bound to the source put
  live by name).
- **A source as an element fill:** `FillKind` `{type: "liveSource", source?, input?, display?}`
  draws a source inside a slide element's box (a camera box), like a video fill. `input` (a
  logical input, resolved through this box's binding) wins over `source` (`HOST (name)` or
  `ip:port`). Older servers read the tag as `unknown` and draw nothing.
- **Alpha:** a source with an alpha plane (keyed graphics, another Vesper's alpha output)
  composites over what is below; `display.alpha` (and the input's `alpha`): `opaque` ignores
  it, `straight` / `premultiplied` override what the source says.
- Interlaced sources are woven (two fields → one frame); H.264 / HEVC sources (NDI|HX
  cameras) are decoded with the system FFmpeg (`unsupported` only where it has no decoder for
  the codec). Their sound, uncompressed or AAC (NDI|HX cameras, decoded with the same FFmpeg),
  plays on the program bus (the `videoInput` layer level), paired with the pictures by
  timecode.

## Remote API compatibility

Existing Stream Deck / Companion button profiles call the presentation remote REST API's
endpoints (`/version`, `/v1/...`). Vesper answers the commonly used ones on a port of its own,
**off by default**: `PUT /api/v1/remote-compat {"enabled": true, "port": 50001}` (Oriel:
Settings ▸ Network & IDN ▸ Control surfaces). The setting is kept on the box
(`machine/remote-compat.json`) and applied at once (changes sent at the same time are applied one after the other); a port
that can't be opened is reported in `problem` (with `listening: false`) and tried again at the
next change or start. Port `0` takes
a free one (`listeningPort`).

- **Auth is the API's:** requests from the server machine are trusted (same `Host` rule as
  `/api/v1`); every other client sends a paired site key as `Authorization: Bearer <key>` or
  `?token=<key>`, else `401`. Old profiles that send no key work only from the server machine.
  Its triggers are plain `GET`s, which any web page can send (`<img src=…>`), so a request a
  browser makes for a page (`Sec-Fetch-Site` other than `none`, or any `Origin` or `Referer`) is
  never the server machine here: it needs a key too. Button panels and scripts send none of
  these; a URL typed into the address bar (`Sec-Fetch-Site: none`) still works.
- Commands run like `POST /api/v1/commands`; triggers answer `204`, errors the API's JSON error
  with its status (`404` unknown id, `409` nothing live, `400` a bad layer or operation).
- `{id}` is a UUID, a name (case-insensitive) or a 0-based index in the list's order (sort key,
  then name). Lists answer `{"id": {"uuid", "name", "index"}, …}` objects.

| Endpoint | Vesper |
|---|---|
| `GET /version` | `{name, platform, os_version, host_description: "Vesper <version>", api_version: "v1"}` |
| `GET /v1/trigger/next`, `/v1/trigger/previous`; `/v1/presentation/{active\|focused}/{next\|previous}/trigger` | `next`, `prev` |
| `GET /v1/presentation/{active\|focused\|id}/trigger`, `…/{index}/trigger` | `triggerSlide` (first slide / `index`; the live presentation keeps its playlist item) |
| `GET /v1/presentation/active`, `/v1/presentation/slide_index`, `/v1/status/slide` | the live presentation; its slide index; current and next slide `{uuid, text, notes}` |
| `GET /v1/playlists`, `/v1/playlist/{id}/trigger`, `/v1/playlist/{id}/{index}/trigger` | playlists (folders left out); `triggerPlaylistItem` (first presentation or media item / `index`-th item) |
| `GET /v1/clear/layer/{layer}` | `clearLayer` (`audio`, `props`, `messages`, `announcements`, `slide`, `media`, `video_input`) |
| `GET /v1/clear/groups`, `/v1/clear/group/{id}/trigger` | clear groups; `clearGroup` |
| `GET /v1/timers`, `/v1/timers/current`, `/v1/timers/{start\|stop\|reset}`, `/v1/timer/{id}/{start\|stop\|reset}`; `PUT /v1/timer/{id}/increment` (body: seconds); `GET /v1/timer/system_time` | timers, their values (`time`, `state`); `timerStart` / `timerStop` / `timerReset` (every timer or one); `timerAdjust`; Unix time |
| `GET /v1/messages`; `GET`, `POST /v1/message/{id}/trigger` (body `[{name, text: {text}}]`); `GET /v1/message/{id}/clear` | messages; `messageShow` with token values; `messageHide` |
| `GET /v1/looks`, `/v1/look/current`, `/v1/look/{id}/trigger` | looks; the live look; `setLook` |
| `GET /v1/props`, `/v1/prop/{id}/trigger`, `/v1/prop/{id}/clear` | props (`is_active`); `propShow`; `propHide` |
| `GET /v1/macros`, `/v1/macro/{id}/trigger` | macros; `triggerMacro` |
| `GET`, `PUT`, `DELETE /v1/stage/message` (PUT body: a JSON string) | the stage message; `stageMessage`; `stageMessageClear` |

Everything else (transport, media and audio playlists, library documents, thumbnails, the status
stream) answers `404`. Vesper's own API (`/api/v1`) covers all of it; the Companion module in
`integrations/companion/` uses that.

## Presence and edit locks

Who has which presentation, theme, stage layout, prop, timer, playlist or collection open, where,
and who is editing it (capability `presence`; the places `show` and `timers` with capability
`presenceBrowsing`; plan in `docs/PRESENCE-PLAN.md`).

- **Presence.** Over the WebSocket a client sends what it has open, whenever that changes and
  after every (re)connect: `{"type":"presence","clientId":"…","computer":"Booth laptop","open":[{"kind":"presentation","id":"…","place":"edit"}]}`.
  The list replaces the one sent before (at most 32 entries; more is an id-less `badRequest`
  error). `place` is `edit` (slide editor), `reflow`, `library` (the Library page; with kind
  `collection`, the collection it shows), `show` (the Show page, browsing: its playlist
  (`playlistNode`) and presentation) or `timers` (the Timers page: the timer it shows); an
  unknown place reads as `other` (capability `presenceBrowsing`; an older server refuses the
  whole message, so a client sends `show` and `timers` only with that flag). The server lists
  every place to every client: a client must read a place it doesn't know as `other`. Oriel
  releases before `presenceBrowsing` don't, and name a viewer on the Show or Timers page
  "undefined" in the who's-viewing list (cosmetic; updating Oriel fixes it). Each entry may
  name its `collection` (the collection the client shows; Oriel sends it, see *Per
  collection* below). `clientId` is the one the
  client sends with its edits (`X-Client-Id`); `computer` defaults to the hello's
  `clientName`. Each WebSocket connection that has reported is a **session**; it ends when the
  socket closes or the heartbeat gives up on it (60 s of silence). Connections that never
  report aren't listed.
- `GET /api/v1/presence` → `PresenceList {clients, locks}`: `PresenceClient {session, clientId?,
  name, user?, computer?, open, server?}` (`name`: the client's key name, or `server machine`; `user`: the
  site user it signed in as) and `DocumentLock {kind, id, clientId, name, user?, computer?,
  since, server?, collection?}`. Every change is sent to every client as `{"type":"presenceChanged","presence":{…}}`
  (the whole list).
- **Edit locks are hard.** These writes check the document's lock: `POST
  /presentations/{id}/edits`, `/move` and `DELETE /presentations/{id}`; `PUT`, `DELETE
  /themes/{id}` and `POST /themes/{id}/edits`; `PUT`, `DELETE /stage-layouts/{id}` and `POST
  /stage-layouts/{id}/edits`; `PUT`, `DELETE /props/{id}` and `POST /props/{id}/edits`; `PUT`,
  `DELETE /timers/{id}` (a timer's settings: starting or stopping it is a command, never
  locked). Playlists are never locked (their edits are small operations the operator makes
  during a service; presence only). The writer is the `X-Client-Id` header, else the edit body's
  `clientId`. When another client holds the lock the write answers **`423 locked`** (the
  message names the holder; nothing is changed). Otherwise it goes ahead and, when the writer
  has a live session with the document open in a place that edits it (`edit`, `reflow`,
  `library`, `timers`; never `show`), takes the lock (the first edit locks; opening alone
  doesn't). A writer without a live session (a script, no `clientId`) never takes a lock.
  Reading, duplicating and other documents are never locked.
- `POST /api/v1/presence/locks` `TakeLock {kind, id, takeOver?}` with `X-Client-Id` (`400`
  without it) → `DocumentLock`: takes the lock (for a client with a live session; `409`
  otherwise). Held by another client: `423`, unless `takeOver: true`, which moves it to the
  caller at once (no admin needed). `DELETE /api/v1/presence/locks/{kind}/{id}` with
  `X-Client-Id` releases the caller's lock (`204`).
- **A lock ends** when its holder's presence no longer lists the document in a place that edits
  it, or when the holder's
  last session ends. Nothing is stored: a restart frees every lock.
- **Site-wide.** On a site with a Codex, a show box reports its clients to the Codex box and
  shows the site's list: `GET /presence` and `presenceChanged` on any box list every client
  of the site, and `PresenceClient.server` / `DocumentLock.server` name the Vesper a client of
  another box is connected to (absent for the box's own). Locks are held on the Codex box: a
  lock taken through one box refuses writes through every other (`423`), and `POST` /
  `DELETE /presence/locks` on a show box act on the Codex's locks. A show box that can't reach
  the Codex shows its own clients only (its writes answer `503` then). Over the link:
  `vesper.codex.presence`, `vesper.codex.lock`, `vesper.codex.presence_changed` (each list
  stamped with the Codex's presence generation: a show box never goes back to an older one).
  Across versions: a box's report and lock request and the Codex's answers say `allPlaces:
  true` (they read every place, an unknown one as `other`); a peer that didn't say so (a
  release before the places `show` and `timers`) gets clients cut down to `edit`, `reflow` and
  `library` (a timer's settings as `library`, the Show page left out), so a site mid-upgrade
  keeps its site-wide presence and locks.
- **Per collection** (F08-1). Two collections can hold the same document IDs (a show box that
  re-uploads its collection after leaving and rejoining the site makes a second one). A lock is
  in the collection its write or take is for (a show box's forwarded collection on the Codex,
  else the box's active collection) and says so in `DocumentLock.collection`; locks of two
  collections never block each other. `OpenDocument.collection` (optional) names the
  collection the client has the document open in: only an open entry in the lock's collection
  takes or keeps a lock. A client shows only the entries and locks of the collection it shows
  (Oriel's badges, "*X* is editing" and lock banners). An entry or lock without a collection
  (an older client, show box or server) matches the document in any collection.
- The client that lost a lock learns it from `presenceChanged`; its writes since get `423`, so
  it keeps what it hadn't saved and offers it (Oriel keeps the typing and offers "Take back").
  Locks come before `If-Match` and `expectText`, which apply as before.
- **Per box for now:** each box keeps its own clients' presence and locks, and checks them
  before a show box forwards a write (the Codex box checks forwarded writes against its own
  clients' locks; a forwarded write never takes one). Site-wide presence over the
  box-to-Codex link is planned.

## Object builds

A slide's `builds` (`Build[]`, omitted when empty) is its build order: `{element, paragraph?
(a per-paragraph build: one paragraph of the element's text, from 0, faded in place, every
effect as a dissolve; skipped when the text has no such paragraph), mode?
("in" | "out", default in), start? ("onNext" default, "withPrevious", "afterPrevious",
"withSlide"), delay? (s), transition? (the shared `Transition`; omitted = cut)}`. The order
splits into steps: step 0 plays with the slide (`withSlide` builds, and `withPrevious` /
`afterPrevious` ones before the first `onNext`); each `onNext` build opens the next step.
`next` takes the live slide's next build step before it moves to the next slide (no layer
transition: only the elements move); `prev` takes one back, replaying the step it leaves in
reverse (its timing mirrored; a step of cuts cuts back at once), and at step 0 goes to the
previous slide. Triggering a slide starts it at step 0; each layer (slide,
announcements) keeps its own progress, so a slide triggered on the other layer leaves it alone.
`next` / `prev` step the builds of the live slide the position is on, and the number of steps
always follows the slide as it is now (an edit of the live slide's builds counts at once).
`state.build` reports `{layer, presentation, slide, step, steps}` for that slide while it has
builds; `state.cursor` (the stage's next slide) is always the next *slide*. Elements drawn by an `in` build that has
not played are hidden, `out` builds hide theirs once played; `dissolve` fades, `push` / `slide`
move the element from or past the canvas edge, `zoom` scales and fades it, `wipe` plays as a
dissolve. Thumbnails and the editor render show every element. `setSlide {builds}` replaces the
order (at most 1000 builds, else `400`). A build that names an element the slide doesn't have
(its element was deleted) is kept but ignored: it takes no step and draws nothing, it can be
sent back with the rest of the order (and an undo that restores it applies), and it plays again
when the element comes back (an undone delete). Older servers keep `builds` in the
document and show every element.

## Themes

Themes are **linked** (design: `docs/THEMES-PLAN.md`): a slide made from a theme can **follow** it, so editing the theme restyles every song that uses it, while a slide can still override single properties.

- **The link.** A slide follows its theme when it has `templateOrigin` (`{theme, slide}`: the template slide) **and** `themeLink` (`{overrides?}`: `background`, `transition` and `removed:<template element id>` that it sets itself). Its elements that come from the template have `fromTheme` (`{element, overrides?}`: the template element and the properties the slide overrides: `name`, `bounds`, `rotation`, `opacity`, `flip`, `hidden`, `locked`, `aspectLocked`, `shape`, `fill`, `stroke`, `shadow`, `feather`, `scroll`, `visibility`, `dataLink`, `text.paragraphs` (a decoration's text), `text.defaultStyle`, `text.defaultParagraph`, `text.verticalAlign`, `text.fit`, `text.fontScaleFactor`, `text.margins`, `text.textShadow`, `text.outline`, `text.lineMask`, `text.fill`). A slot's text and picture are the slide's content, never a property. Other elements are the slide's own. Slides without `themeLink` (every imported presentation) are plain copies, as before.
- **Overrides are kept by the server**: after every edit of a following slide, each element's `overrides` lists the properties that differ from its template element (one set back to the theme's value follows the theme again); a deleted theme element is recorded on the slide. Clients only read them (the editor marks them).
- **Applying**: `applyTheme {theme, template?, slides?}` (all slides when `slides` is omitted) makes slides follow the theme: each gets `template`, else the template slide named like the one it was made from, else the theme's first. The template is applied (content kept, the previous theme's elements go; a slide without a text slot pours its largest text box into the template's), then linked. `resetToTheme {slide, element?, properties?}` clears overrides (the slide's own and every element's; one element's; or only the named properties) and restyles. `unlinkTheme {slides?}` keeps the look as a plain copy. `linkTheme {theme?, slides?}` (batch 9) links slides that don't follow a theme **keeping their look** (imported songs): each follows its `templateOrigin` template slide when that fits, else the template slide (of `theme` when given) with the most matching elements and then the fewest overrides; elements are paired bottom-up with the template's (same slot, else same name and kind) as far as the z-order allows, everything that differs is recorded as an override, and the server checks that resolving gives the slide back, so nothing on screen changes. Slides that can't be linked that way stay as they are (only the linked ones appear in `applied`). They are applied as `replaceSlide {slide}` (the whole new slide; its inverse is the old one), and the server's override bookkeeping after an edit is one more `replaceSlide` per slide in `applied`.
- **Editing a theme** works like a prop: `GET /themes/{id}/document` is a presentation with the theme's ID, name and canvas size and one section whose slides are the template slides, each labelled with its template's name (`setSlide {label}` renames it). `POST /themes/{id}/edits` takes the presentation edit ops, including adding, duplicating (a new template slide), moving and deleting slides; sections, `splitSlide`, `mergeSlides`, arrangements and the theme ops are refused (`400`), and so is deleting the last template slide. **Every change of a theme** (edit, rename) re-resolves, in the same write, every slide that follows it: template elements in the theme's order with the slide's content and overrides, new template elements added (empty slots), slides' own elements on top; a slide whose template slide was deleted keeps its look, unlinked. Each presentation that changes gets its own `documentChanged` (no `ops`: read it again), and its thumbnails new `ETag`s.
- **Template slides and roles** (batch 9): a template slide's roles are its slots (`placeholder.slot`: `lyrics`, `title`, `scripture`, `reference`, …); `setElement {patch: {placeholder}}` gives a box a role or clears it (`null`: decoration). A slot whose role is cleared keeps each following song's text (recorded as a `text.paragraphs` override) instead of showing the template's sample. `GET /themes/{id}/used-by?template=<template slide id>` lists only the presentations with a slide following that template slide (and messages using it), so a client can say who a delete affects; following slides keep their look, unlinked, when their template slide is deleted (undoing the delete brings the template slide back, not the links).
- **New themes** (`POST /themes` without `document`) get three template slides, Lyrics, Title and Scripture (with a Reference slot), white Arial on black, on the show's default canvas size; the name defaults to "Theme" (numbered when taken). `POST /themes/{id}/duplicate` copies it with fresh IDs ("*name* copy"); nothing follows the copy.
- **Deleting** a theme that presentations follow is refused (`409` with `current: {usedBy: DocumentUse[]}`) unless `?reassign=<theme>` (they follow that theme, template slides matched by name, else its first) or `?unlink=true` (they keep their look as copies). Deleted themes go to the item trash and can be restored from it. Messages naming a deleted theme fall back to the built-in banner.
- `documentChanged` uses kind `theme`. The `themeEditing` capability says the server has all of this.

## Timers, messages and props

Timer, message and prop documents are edited with whole-document `PUT`s, like screens: create with `POST` and a partial document (the server fills in the ID, a name such as "Timer 2", the sort key and defaults; a new timer without a `kind` counts down 5 minutes), update with `PUT` and `If-Match: "<revision>"` (`409` with `current` on a mismatch), delete with `DELETE` (`204`). Validation errors are `400` with `error.field` (a countdown runs 0 s – 99 h, a time of day is 0 – 86399, token names are unique, non-empty, without leading or trailing spaces and without `{`, `}` or `$`; inner spaces are allowed, as in `${Child Number}`). `documentChanged` events use the kinds `timer`, `message` and `prop`, with the new `revision` and the `clientId` (`X-Client-Id`). Deleting a timer, message or prop that is in use drops it from the show (its layer clears).

- **Messages.** `text` holds `${name}` placeholders (`{name}` works too). Each token has a `kind`: `text` (`defaultValue`; `messageShow` gives values), `timer` (`timer`, `format`: the timer's value), `clock` (`format`). The text goes into the first text slot of the message's `template` (`{theme, slide}`: a template slide of a theme; its other text slots are emptied), else its first text element; without a template the server draws a built-in lower-third banner (translucent black bar, white centred text). Messages appear on screens whose look shows the messages layer; the last one shown is drawn.
- **Props.** A prop is one slide on its own canvas (`size`). `POST /api/v1/props` with `fromSlide: {presentation, slide}` copies that slide's elements (fresh IDs, no actions) and canvas size. In the Edit view a prop is edited as a one-slide presentation: `GET /api/v1/props/{id}/document` (the wrapper: the prop's ID, name and canvas size, one section with the prop's slide), `POST /api/v1/props/{id}/edits` (the presentation edit ops; ops that add, delete, move or split slides or sections, arrangements and slide actions are refused with `400`), `GET /api/v1/props/{id}/slides/{slideId}/render` (the editor picture).
- **Live data.** Screens draw data-link elements with live values: timers (with their format and colour triggers; a link without colour triggers turns amber while its countdown has `warningSeconds` or fewer left), the clock (in the box-wide format where the link leaves it open, see `setClockFormat`), the current / next slide's text, notes, label and section, slide counts, playlist item names, the stage message, video / audio countdowns, the live presentation's name (`presentationName {source?: "presentation" | "announcements"}`) and notes (`presentationNotes`), the song's copyright line (`ccliText`: from its `songInfo` and the show's `ccli` settings, the `layout` tokens or, without one, title / author / `© year publisher` / `CCLI Song #` / `CCLI Licence #` one per line), and (on stage screens) slide pictures. **The copyright line on its own:** with the show's `ccli.enabled` and the song's `songInfo.display`, the slide layer draws the CCLI template (`ccli.template`, laid out at the show's `defaultCanvasSize` and scaled to the song's canvas; without one a built-in line of small white text in the bottom-left corner) over the song's slides that `ccli.showOn` names (`firstSlide`, the default; `lastSlide`, `firstAndLast`, `allSlides`), counted in the play order (an arrangement's repeats apart), on every audience screen that shows the slide layer (over a look's template override too); its `ccliText` elements show the line. A timer link's `show` (`value`, default; `elapsed`: a countdown's duration minus its value; `remaining`: a count-up timer's end minus its value; empty where there is none) picks the time it shows. A `songArtwork` link is a picture: the element is filled with the live song's `songInfo.artwork` (a media asset, fitted), or drawn without its fill when there is none. Visibility conditions are evaluated (timer `hasTimeRemaining` / `hasExpired` / `isRunning` / `notRunning`, `elementHasText`, `videoInput {input, active?}` (the input on the video-input layer), and since batch 12 `message {message?, active?}` (a message, or any, on the messages layer), `stageMessage {active?}`, `layer {layer, active?}` (a show layer has content), `playlistItem {which?, active?}` (the live item's playlist has a current / next item or header), `videoCountdown {state?}` and `audioCountdown {state?}` with `hasTimeRemaining` / `hasExpired` / `isRunning` / `notRunning` / `looping` / `notLooping` (nothing live counts as expired, not running, not looping); `active` defaults to true). Older servers read the new links and conditions as `unknown` (authored text, always shown). A screen re-renders when a value it shows changes: at most once a second for clocks and timers (a timer showing tenths changes its screens once a second), at once when the slide changes. Thumbnails and editor renders show the authored (design-time) text and every element.

## Stage display

A screen with `kind: {"type": "stage"}` is a **stage screen**: it shows a stage layout to the performers and **never** the audience layers (background media, slides, props, audience messages, announcements). `setScreensEnabled` with `role: "stage"` (Ctrl+2 in Oriel) switches every stage screen to black and back.

- **Stage layouts** are one-slide documents (`StageLayout {id, name, sortKey, size, slide}`) whose elements carry data links: current / next slide text, notes, clock, timers, video countdown, playlist item names, the stage message, slide pictures. They are created, edited and deleted like props (REST table above; in the Edit view as a one-slide document; the Edit view's insert toolbar has a **Data link** menu). `POST /api/v1/stage-layouts` with `"template": "currentNext" | "lyricsClockTimer" | "notes" | "musician"` starts from a built-in template (1920 × 1080); without one the layout is blank. `documentChanged` uses kind `stageLayout`.
- **Which layout a stage screen shows** (its **theme**, `state.stageScreens[].layout`) is the most specific of: a switch for that screen in `state.stageLayouts` (a stage-layout slide action, or `setStageLayout`), a switch for every stage screen (an action without a screen), the live look's theme for the screen (`Look.stageScreens`, see [Looks](#looks)), the first stage layout in sort order, and the built-in "Current / Next" layout (`layout: null`) when the data folder has none. Switches are temporary: they last until the next look change (`setLook` or a look action, also of the look already live), are not stored, and are gone after a restart, where the live look (remembered) decides again. Choices naming a deleted layout are skipped.
- **Next slide** is the slide `next` would trigger (`state.cursor`): the play order (the arrangement, see Navigation), skipping disabled slides, on into the next presentation item of the playlist the slide was triggered from.
- **Slide pictures** (`slideImage` links, current or next) show the **slide layer only**: the slide drawn on black at the element's size, with its live data, without background media, props or messages. They change with the slide. The element's own text is not drawn.
- **Stage message** (`stageMessage`, `stageMessageClear`; `state.stageMessage`): shown in the layout's stage-message elements (`message` links), else in a built-in banner along the top (large white text on an opaque black bar). With `flash`, the banner (or a message element whose link has `flash`, in its `flashColor`, default red) turns red and back every 0.4 s for 4 s. Audience messages are not shown on stage screens.
- Stage screens cut (no dissolves). Clocks and timers re-render them at most once a second; a slide change, a message or a layout change at once.

## Chords

Batch 16. Songs carry chords for the band; audience screens never show them.

- **On the lyrics.** A paragraph has `chords?: ChordMark[]`, each `{at?, chord}`: the chord as written (`"G/B"`, `"Am7"`, `"N.C."`) and the character it sits over (`at`: an index in Unicode characters into the paragraph's plain text, default 0; the text's length = after the last character). Chords are not text: `plainText`, search, the slide grid and data links that show slide text ignore them. A text box draws them above the words only when its `chords` display is on (`TextBox.chords?: ChordDisplay {show?, color?, size?}`: colour default warm yellow, size a fraction of the line's text size, default 0.7); every line with chords then gets a chord row above it, each chord left-aligned over its character and pushed right past the chord before it when they would overlap. `setSlideText` keeps a changed line's chords on their words (characters before and after the changed part keep theirs; a chord inside it keeps its offset, at most on the last new character; when lines are inserted, deleted, split or joined, the changed block is remapped as one text, so each chord stays on the line holding its character and an inserted line has none); `replaceTextBox` takes the paragraphs as sent.
- **The song's key.** `SongInfo.originalKey` is the key the chords are written in; `SongInfo.transpose?` (semitones, default 0) is how far the band plays it from the written chords (the song's key control). `SongInfo.tempo?` is the song's tempo as its file gives it (usually beats per minute, "72"; the ChordPro and SongSelect imports fill it from `{tempo}`, the ChordPro export writes it). The ProPresenter importer reads chords from the text's `chord` custom attributes, the chord display from `chordPro` (shown, its colour), the written key from `music.originalMusicKey` / `music.original` and `transpose` from the user key (`music.user`).
- **Musician stage view.** Two data links: `chordChart {which?: "current" | "next"}` shows that slide's lyric lines (the text `slideText` would show) **with their chords above the words** (the element's own text style; chords drawn in its `text.chords` style, shown even when it is off), and `songKey` the live song's key line (`"Key A"`, `"Key A · Capo 2 (G shapes)"`, `"Capo 2"`, or empty). Both follow the stage layout's **chord view** (`StageLayout.chords?: ChordView {transpose?, capo?, accidentals?: "auto" | "sharps" | "flats", notation?: "letters" | "nashville"}`): the chords shown are the written ones moved by the song's `transpose` + the view's `transpose` − `capo` (a guitarist's layout with a capo reads the shapes; a keys player's layout without one reads concert pitch); the key line names the concert key and, with a capo, the shapes' key. "What's next" is `sectionName {which: "nextSection"}`. The built-in template `musician` ("Musician (Chords)": key line, current section, the current slide's chord chart, the next section's name and the next slide's chart, clock and timer) starts such a layout; set the view with `PUT /stage-layouts/{id}` (`chords`). A `next` chart that falls into the next playlist item uses the live song's key.
- **ChordPro.** `POST /api/v1/chordpro/parse` (`ChordProParse {text, name?, linesPerSlide?, like?, split?}` → `ChordProParsed {presentation, sections, slides, chordLines, secondLanguageSlides, unpairedStanzas, capo?}`, `400` when the text has no lyric lines) reads a ChordPro song (`[C]Morning [G/B]light` lines; `{title}`, `{artist}`, `{composer}`, `{key}`, `{capo}`, `{tempo}` (kept verbatim in `songInfo.tempo`), `{ccli}`, `{copyright}`, `{year}`, `{album}`; `{start_of_verse}` / `{sov}`, `{soc}`, `{sob}`, `start_of_<kind>`, `{chorus}` repeats; `{comment: Chorus}` or a heading line names a section; chord lines above lyric lines are read by column; tabs and grids are skipped) into a new, unsaved presentation: sections named like other imports ("Verse 1", "Verse 2", "Chorus", "Bridge", linked to the global group of that name), a slide per stanza (or per `linesPerSlide` lines), text styled like `like`'s, an arrangement when sections repeat; a song with a CCLI number gets `songInfo.display` (its copyright line shows, see SongSelect below). Create it with `POST /api/v1/presentations {document, library}`. `GET /api/v1/presentations/{id}/chordpro` writes a presentation as ChordPro (`text/plain`, attachment `<name>.cho`: metadata, sections in document order, the slides' primary text with chords inline). **Two languages** (`docs/DUAL-LANGUAGE-PLAN.md` §2): `split` (`SecondSplit`: `{type: "none"}` (default), `"alternating"` (lines alternate in each stanza), `"line"` (a `---` line: first language above, second below), `"inline", separator` (`first / second` inside each line, outside the chords), `"comments"` (`{ci: …}` / `{comment_italic: …}` lines inside a stanza), or `"auto"` (the file's `{meta: second_language_split …}`, else a `---` line, else none)) takes each stanza's second language out into its slide's second text (`Slide.translation`, language from `{meta: second_language xx}`, a language code like `language`; `{meta: language xx}` is the presentation's own `language`); chords stay on the first language, and are dropped from second-language lines. Only italic comments are the second language in the comments split: `{c: …}`, `{cb: …}` and `{highlight: …}` notes are skipped. A stanza split into several slides (`linesPerSlide`) splits its second lines with its lyric lines when they pair line by line (a line of chords alone takes none); otherwise all of them stay on the stanza's first slide, counted in `unpairedStanzas`. The export writes slides' second texts as `{ci: …}` lines after their own lines (a slide's empty paragraphs are not written as blank lines inside it: leading and trailing ones are dropped, inner ones split it into stanzas, each with its own `{ci: …}` lines when they pair), with `{meta: second_language xx}` and `{meta: second_language_split comments}` in the header, so `auto` reads it back the same way; the presentation's `language` is written as `{meta: language xx}`. The edit op `applyChordPro {text}` puts a ChordPro text's chords on the song's lines with the same words (ignoring case and punctuation), see the edit ops.
- **SongSelect.** `POST /api/v1/songselect/parse` (`SongSelectParse {data?, text?, fileName?, name?, linesPerSlide?, like?}` → `SongSelectParsed {format, presentation, sections, slides, chordLines, licenseNumber?, duplicates?}`) reads a song a church's subscriber downloaded from CCLI SongSelect, or SongSelect lyrics pasted as text, into a new, unsaved presentation (Vesper never contacts CCLI). `data` is the file's bytes as base64 (UTF-8 with or without a byte-order mark, UTF-16 with a mark or recognisably without one, else Windows-1252; at most 2 MiB), `text` pasted text; `fileName` is a hint, the content decides the `format`: `lyrics` (the title on the first line; sections from heading lines "Verse 1", "Chorus", "Pre-Chorus", "Bridge", "Tag", "Ending", … and their names in other languages, kept as written, a blank line ending a section; the footer's authors (` | `-separated) next to `CCLI Song # n` (before it in newer files, after it in older ones), `© year owners` (owners `|`- or `;`-separated) and `CCLI License # n`), `usr` (SongShow Plus `.usr` / `.bin`: `[S A<ccli#>]`, `Title`, `Author`, `Copyright`, `Admin`, `Keys`, `Fields` and `Words` with `/t` and `/n`) or `chordPro` (the ChordPro reader above, which also takes SongSelect's `{author}`, `{ccli_license}`, a `{copyright}` starting with `©` or a year, and the same footer as comments or plain lines). Sections are built as the ChordPro import builds them (global groups of the same name, a slide per stanza or per `linesPerSlide` lines, a section repeated with the same words is an arrangement repeat). `songInfo` gets the title, `authors` (", "-joined), `ccliNumber`, `copyrightYear`, the owners as `publisher` ("; "-joined, "(Admin. by …)" from a `.usr`), `originalKey` and (ChordPro) `tempo`; `display` is on when it has a CCLI number, so with the show's `ccli.enabled` the copyright line (title, authors, `© year publisher`, `CCLI Song #`, and the show's own `CCLI Licence #`) shows under the words. `licenseNumber` is the licence the file carries (informational: the line uses the show's `ccli.licenseNumber`). `duplicates` lists the presentations with the same CCLI song number (digits compared). `400` when there are no lyrics, `data` isn't base64, or the file or text is too large.
- **Editor render** with `chords=1` (`…/slides/{slideId}/render?w=&chords=1`) draws every text box's chords (the Edit view's chord view).
- **Transposition rules** (`model::chords`): a chord is a root `A`–`G` with `#` / `b`, a suffix kept as written (`m`, `7`, `sus4`, `add9`, `maj7`, `6/9`, `dim`, `+`) and an optional bass note after the last `/`; anything else is shown unchanged. Spelling: `sharps`, `flats` or `auto` (by the key shown: flats in F, Bb, Eb, Ab, Db and their relative minors, Gb / F# as written; without a key, as written). Nashville numbers (`1`, `5/7`, `6m7`, `b7`) are relative to the written key and need one (letters without).

## Live captions

Speech turned into caption text on the server (IDN's `idn-captions`: whisper.cpp on the server's
GPU or CPU, in a worker process of its own; nothing leaves the box but the text), drawn on the **captions layer** (`captions`, the
top-most visual layer, above messages and under a screen's mask) and optionally sent on the network
(`docs/CAPTIONS-PLAN.md`).

- **Configuration** (`GET`/`PUT /api/v1/captions/config`, a machine document): `enabled`;
  `source` `{type: "program"}` (the program audio bus, default), `{type: "liveSource", name}` (a
  network source's sound; its receiver is kept open while captions listen) or `{type: "external"}`
  (no speech engine: lines come from `POST /api/v1/captions/lines`); `language` (`en` default;
  another language needs the multilingual `large-v3-turbo`, and `auto` picks it); `model` (`auto`
  default: the server measures itself once and takes the largest model that keeps up, else a name
  from `GET /captions/models`); `processor` (`"cpu"` default; `"gpu"`: a GPU through Vulkan, in the speech worker, which costs
  frames where the screens render on the same GPU); `gpuDevice` (which GPU with `"gpu"`, IDN's
  GPU choice as text: absent or `"auto"`, the default, a graphics card of its own (the most memory
  first) and without one the CPU, never a GPU built into the processor; `"integrated"` (or
  `"any"`): any GPU, a built-in one too, a card still first; a GPU's `index` from
  `GET /captions/gpus` as text; or a name, the first GPU whose name contains it. Stored in IDN's
  text form (`"auto"` left out, `"any"` as `"integrated"`, a numeric name as `"name:3060"`); one
  not on this machine is kept, and whisper takes the `auto` choice meanwhile); `words` (names to spell right); `keepMusic` (caption sung lines too;
  off by default since speech recognition invents words over music); `maxLines` (1–4, default 2);
  `style {font?, size? (56, px at 1080 lines), color?, background? (alpha 0: no band), position?
  ("bottom" / "top"), margin? (40)}`; `audience` (default true: the layer on audience screens, per
  look with `LayerVisibility.captions`), `stage` (also on stage screens, over their layout),
  `network` (each line also on an IDN Open Protocol (compatible with NDI®) text-only source called
  "Captions", `text/1`). The engine restarts only when the source, model, language, processor
  (and `gpuDevice` on the GPU), words or `keepMusic` change.
- **Processor.** `state.captions.device` names what whisper runs on (the GPU's name, or
  `"CPU (N threads)"`) and `gpu` says whether that is a GPU. A GPU that can't be used never stops
  captions: with `"gpu"` and no GPU for the choice (with `auto`, a machine with a built-in GPU
  alone; or a server built without GPU support), or a GPU that fails
  to load the model (no memory, a driver error), or whose worker ends, whisper runs on the CPU and
  `note` says why (until captions restart: switched off and on, or the settings changed). The
  `auto` model's choice is measured per device, so the CPU fallback may take a smaller model.
  Servers before GPU captions leave `processor`, `gpu` and `note` out (CPU only).
- **Models** are fetched once, on first use, from whisper.cpp's files at a pinned commit (size and
  SHA-256 checked) into the data folder's `cache/whisper/`; `state.captions.status` is
  `downloading` meanwhile, with `progress` (0–100, when the size is known), `downloaded` (bytes so
  far) and `downloadSize` (bytes, when known), and `detail` naming the model. With `model: "auto"`
  the models it measures are downloaded the same way (IDN v0.3.3's `auto_choose_with`). Servers
  before IDN v0.3.3 leave `downloaded` / `downloadSize` out, and give no progress while `auto`
  measures. An offline server takes the file copied there by hand.
- **Lines.** A draft is corrected in place until it is final; the screens show the last
  `maxLines` lines (`state.captions.lines`, the last may be a draft) and clear them after 8 s
  without a new line (the state keeps them). `clearLayer {layer: "captions"}` takes them off the
  screens; captions keep running. `clearAll` and clear groups leave captions alone.

## Transcripts of recordings

Capability `transcripts`. The speech of a sound, a video or a desk recording in the media library written
out with its times, **on this server and only when a person asks** (nothing starts one by itself).
IDN's media library keeps the jobs and the transcripts (beside what they are of; deleted with it),
whisper runs in a worker process on the CPU at the lowest priority, one transcript at a time.
Everything but the status needs an operator; making, deleting and downloading are audited
(`transcripts.make`, `.delete`, `.download`). They are where the media library is: a show box
answers `409 codexElsewhere`.

| Route | |
|---|---|
| `GET /api/v1/transcripts` | `TranscriptsStatus {available, problem?, busy?, models, languages, download?, downloadProblem?, jobs}` |
| `GET /api/v1/transcripts/items/{item}` | `TranscriptItem {item, title, recording, seconds, tracks: [{track, name}], kept: [{track, language}], problem?}`; `item` is the library's id (`CantorRecording.libraryId`; a media asset's `location.id`). `tracks`: a recording's, or the sound tracks of a file with several (`track: 0` is a file's first, whose transcript is kept with `track: null`). `problem`: none can be made of it |
| `GET /api/v1/transcripts/items/{item}/transcript` | `?language=L&track=T`: `RecordingTranscript {item, track, language, model, madeMs, lines: [{startMs, endMs, text}]}`; `404` none kept. `&format=txt` or `srt`: the file |
| `POST /api/v1/transcripts/items/{item}/transcript` | `MakeTranscript {language?, model?, track?, again?}` → `202 TranscriptJob`, or `204` when that one is kept already (`again` makes it anew and replaces it). `409` with a sentence while `busy`, without the speech model, or for a file without sound |
| `DELETE /api/v1/transcripts/items/{item}/transcript` | `?language=L&track=T` → `TranscriptItem` |
| `GET /api/v1/transcripts/items/{item}/sound` | `TranscriptSound {seconds, pieceSeconds, pieces}`: its sound, a video's too, to listen to on the client's computer (never in the room) |
| `GET /api/v1/transcripts/items/{item}/sound/{index}` | `?track=T`: a piece of it, a sound file of its own: Ogg Opus of a desk recording, WAV (mono) of a file (without `track`: the whole mix, or the file's first sound track) |
| `DELETE /api/v1/transcripts/jobs/{job}` | stops one (`204`) |
| `POST`, `DELETE /api/v1/transcripts/models/{name}` | downloads a speech model (`204`; follow `download` in the status); stops its download |

- **What can have one**: every sound and video file (MP3, M4A, WAV, Opus, MP4, …; any of its sound
  tracks), and the desk's recordings in the media library (the whole, or one track: the speaker's
  microphone reads best when there was music). A video without sound has a `problem`; pictures
  have none to make. A recording kept in the desk's own folder isn't in the library.
- **Never during a service**: `busy` says why nothing is made now: a service is on (something put
  live in the last hour, or a Transept stream or recording), Vesper records or streams, the Cantor
  desk records, or live captions listen. A new one is refused then and one under way pauses by
  itself (its job stays `running`; whisper finishes the half minute it has) and goes on
  afterwards. A model's download stops.
- **Jobs**: `TranscriptJob {job, item, track, language, model, state, progress, text, error?}`,
  `state` `queued`, `running`, `done`, `failed` or `cancelled`, `progress` 0–1. The status is
  polled; there is no event.
- **Models** are the live captions' (`cache/whisper/`), so one is downloaded once for both.
  `englishOnly` models take `en` only; `language: "auto"` lets a multilingual one tell.
- Where speech recognition doesn't run, `available` is `false` with `problem` saying why; kept
  transcripts can still be read.
- **In the apps**: Cantor | Live's Recordings page (Transcript…), and in Oriel the menu of a
  sound in the Show page's Audio tab and of a sound or video in its Media tab.

## Thumbnails

`GET /api/v1/presentations/{id}/slides/{slideId}/thumbnail?w=320` returns a JPEG of the slide drawn over its background: the most recent background media action at or before the slide. `w` defaults to 320 and is clamped to 16..1920; the height follows the presentation's aspect ratio.

- The response has a strong `ETag` (a content hash of the slide, its background file, the width and the server version) and `Cache-Control: no-cache`. Send `If-None-Match` and the server answers `304` without rendering anything.
- The server caches thumbnails in memory (LRU) and on disk, under `<data>/cache/thumbnails/<presentation>/<slide>-<w>-<hash>.jpg`. A cached thumbnail comes back in well under a millisecond.
- Thumbnails render on the server's render thread at low priority: a live change always goes first.
- When a presentation is opened, call `POST /api/v1/presentations/{id}/thumbnails?w=320` (or the `prefetchThumbnails` command) so the whole grid is warm. The thumbnail requests that follow are cache hits.

## Editor render

`GET /api/v1/presentations/{id}/slides/{slideId}/render?w=960` is the Edit view's picture of a slide: the slide alone (its background colour, **no** background media), transparent where it draws nothing, as a PNG with straight alpha. `w` defaults to 960 and is clamped to 16..3840; the height follows the canvas aspect ratio. `hide` (comma-separated element IDs) leaves elements out, so an editor can draw the ones being dragged or typed into itself. Nothing is cached (`Cache-Control: no-store`); it renders at interactive priority, behind any pending live change. Add a query parameter that changes with the slide (a content hash) so the browser does not reuse an older picture.

## Live preview

After `{"type":"subscribePreview","screen":"…","fps":10,"width":480}`, the server pushes **binary** WebSocket messages for that screen. It sends one right away, then at most `fps` per second, and only when the picture changed. A slow client drops frames instead of building a queue. The server encodes only while someone is subscribed, and every subscriber of the same screen and width shares one encode.

```text
offset  size  field
     0    16  screen ID: the UUID's 16 bytes (same byte order as its text form)
    16     8  frame counter, u64 little-endian (grows with every new picture)
    24     4  width,  u32 little-endian
    28     4  height, u32 little-endian
    32     …  JPEG (FF D8 …)
```

The frame counter starts again from 0 when the screen's output is re-created (its size, alpha or background changed), without a reconnect: on one socket a screen's frames come in order, so a counter lower than the last one is a new picture, and only a repeat of the same counter can be skipped.

```ts
ws.binaryType = "arraybuffer";
ws.onmessage = (e) => {
  if (typeof e.data === "string") return handleJson(JSON.parse(e.data));
  const v = new DataView(e.data);
  const hex = [...new Uint8Array(e.data, 0, 16)].map((b) => b.toString(16).padStart(2, "0")).join("");
  const screen = `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  const frame = v.getBigUint64(16, true), width = v.getUint32(24, true), height = v.getUint32(28, true);
  const jpeg = new Blob([e.data.slice(32)], { type: "image/jpeg" });
  showPreview(screen, URL.createObjectURL(jpeg), width, height, frame);
};
```

In Rust: `protocol::PreviewFrameHeader::decode(&bytes)`.

## Site

Every Vesper server is always in an IDN site. A server on its own runs its own: the site's **IDN Site Manager** runs in it as a module, so a standalone install is a one-machine site. There is **exactly one Site Manager per site**: a server can instead join another Vesper server's site as one of its machines (below), and its own Site Manager then stops and stays off until it leaves. Machines (other Vesper boxes, IDN Nodes, display boxes) join the site; its users and roles are shared with the site's other tools. Ports follow IDN's port map: discovery **5959**, always (IDN's standard port: nothing moves it, so `SiteStatus.discoveryPort` reads 5959 and machines join a site by its server's host alone), and the Site Manager's own HTTPS API **29202** (`--site-api-port`). Its files live in `<data>/machine/site-manager/` (the site CA key: part of the backup), `machine/site.json` and `machine/site-audit.jsonl`. A damaged `machine/site.json` doesn't stop the server: it is moved aside (`….damaged-<time>`) and the server starts with access `users`, set up (the rolling code gives `operator`), no PCs and no admin password (the site itself is the Site Manager's folder), and says so in its log and in `GET /api/v1/site` (`settingsDamaged: true`; Vesper Site Manager shows it as a warning). It fails closed: until the access is set again (`PUT /api/v1/site/settings` from the server machine or a signed-in admin user, even to the same `users`), a PC nobody signed in on only reads, even on a site with no admin user (a site on `operatorPcs` normally has none); this survives a restart.

- **Joining another server's site** (admins): `POST /api/v1/site/join {server, code?}` with the site server's host name or IP address alone (its discovery server is always on port 5959; a `host:port` is refused with `400`) and, where the site's join mode takes one, a join code from that server (`code_or_approval`: a code joins at once, without one the join waits for an operator's approval there, comparing the code `GET /site/membership` shows; `code_and_approval`: a code, then approval). `POST /site/join {code}` types a code into a join already under way. Refused with `409` while this server's own site still has other machines (they would be left without a site: remove them or move them first), and while it is already in another site. Once in, this server's own Site Manager stops: `enabled` reads `false`, and turning it on again answers `409` until the server leaves. Its paired clients' keys were its own site's: they pair again, once, through the usual steps (approved at the new site's server). `GET /api/v1/site/membership` (also `SiteStatus.membership`) shows where it stands (`state`: `none`, `starting`, `noSite`, `waitingForWindow`, `waitingForApproval` with the comparison `code`, `codeNeeded`, `codeAccepted`, `wrongCode` with `triesLeft`, `codeExpired`, `enrolled` with `connected`, `denied`, `removed`, `error`), with `siteChanged` `membership` when it changes. `POST /api/v1/site/leave` leaves (or stops joining): the server tells the other site, which revokes it and lists it no more (`device_left` there; told only while connected, else the site lists it until it is removed there), and runs its own site again (the same one it had). Removed by that site, the server runs its own site again by itself and forgets that site (`membership` reads `none`): it never asks to join it again by itself, so an admin there can't pull it back in; joining again is a new `POST /site/join`.
- **Turning the Site Manager off** (`PUT /api/v1/site/settings {"enabled": false}`) is refused (`409`) unless the server is in another site (where joining has done it already). `vesper --no-site-manager` keeps it off for testing: a server in no site then can't pair clients.
- **Pairing** (see [Authentication and pairing](#authentication-and-pairing)) makes each client's named site API key with the Site Manager; every server of the site checks keys locally. Pairings waiting for approval (asked without a code at the site's server, ids `p<n>`; relayed by the site's other servers, ids `k<n>`) are listed by `GET /api/v1/site/pairings` (`PairingRequest`: the client, the server it asked at, its address or that server's fingerprint, since when; `launcher`: a Vesper Launcher's machine ID, whose approval makes that machine's Launcher key, see [Updates](#updates)) and answered by an admin (at access `users`, a signed-in one): `POST /site/pairings/{id}/approve`, `POST /site/pairings/{id}/deny {reason?}` (the reason is told to the client). A relayed pairing typed with the code the site gave its relay doesn't wait: the site's server approves it at once (its `key_requested` event has `detail.codeOk: true`; the Site Manager audits the approval as `key_request/approve`, with the machine it came through). A relayed request ends when its server disconnects or after 10 minutes (`key_request_cancelled`). `GET /api/v1/site/api-keys` lists the site's named keys (`SiteApiKey`: name, audience, scope, made when and by whom, `user (via machine)` for a relayed pairing, expiry, revoked, last used and where; never the key); `DELETE /api/v1/site/api-keys/{id}` revokes one (admins): it stops on every machine at once. A key Vesper recorded, when it made it, as made for an Oriel pairing that is still unused 24 hours after it was made is revoked by the site's server (checked hourly; audited as `api_key/revoke_unused` by the `server machine`): it most likely never reached anyone. Only recorded keys are swept, never by name: a key an admin made in the Site Manager is never touched, even one named `Oriel – …` by hand.

Join modes, roles and event names keep IDN's spelling (`code_or_approval`, `operator`, `join_code_wrong`); everything else follows the conventions above.

- **Join mode** (one per site): `approval` (the machine asks, an operator compares the 6-digit code both screens show and approves), `code_or_approval` (**default**: a machine that types a join code joins at once; one without waits for approval) or `code_and_approval` (a code, then approval). Approval needs the approval window open (`POST /site/pairing`).
- **Join codes:** 6 digits shown `"482 913"`, single use, 10 minutes, burned after 5 wrong tries (and an address is refused for 10 minutes after 10 failures). `POST /site/join-code` makes the site code and takes back earlier ones made here; this server shows it (`GET /site/join-code`) until it is used, expires or burns.
- **Access** (`AccessSetup`, the setting `access`; [Site access and pairing](#site-access-and-pairing)) decides who may do the site's admin actions (approve / deny, the approval window, join codes, the join mode, Remove / allow, restart, users, the password, tokens, the settings). Reading the site's state (status, lists, events) needs only pairing; the audit and logs too, except with `users`, where they need a sign-in (any role). The server machine itself is always the site's `admin`.
  - `open` (**default**): every paired PC acts as the site's `admin`. This means **any paired Oriel can approve new devices** into the site (and remove them, issue join codes, change the settings): pairing with the server is the only gate. Choose `operatorPcs` or `users` where that is too open.
  - `operatorPcs`: a PC acts with its role (`PcRole`); a session unlocked with the admin password acts as `admin` until it locks (see [Site access and pairing](#site-access-and-pairing): sessions, the admin password, its lockout).
  - `users`: site users with roles (`admin`, `operator`, `viewer`), shared with the site's other tools. A session signed in as a user (`POST /site/session {user, password}`) acts with the user's own role (the PC's role doesn't apply); nobody signed in, a PC only views. IDN's role rules apply: joins, devices (Remove, restart), users, the password and the settings are the admins'; operators may identify machines and fetch logs. Switching to `users` needs an admin user (`409`), and the last admin user can't be removed or demoted while it is the setup. Should the site lose its admin users anyway (on another tool), a PC nobody signed in on acts as `admin` so the site can't be locked out.
  - Changing the setup is an admin action (`PUT /site/settings`, with `If-Match`; while the site isn't set up, its holder's). `operatorPcs` needs the admin password set; every session ends with a change. Users can be added at any setup, ready for `users`. A user's new password (`PUT /site/users/{name}` with `password`) ends their other sessions (the session that set it stays signed in when it is signed in as them); removing a user ends all of theirs.
  - A refused request is `403 forbidden`, its message saying what is missing (unlock, sign in, a higher role).
- **Tokens** for IDN's engines (`desk`, `switcher`, `display`, `data`, `node`), signed by the site, at most 12 hours. Not for `app:vesper` (`400`): Vesper's own API takes a paired client's key, which revoking stops. Without a signed-in user, any scope the effective role allows, issued to a name of the PC's own, `vesper:<pc id>` (`IssuedToken.user`), so `DELETE /site/tokens/vesper:<pc id>` ends one PC's tokens and no one else's (an admin, or that PC itself, locked or not). With `users` they are issued to the signed-in user when their own role allows the scope (viewers `read`; operators and admins also `control`, `bus:<bus>` and `iem:<mix>`), else to the PC. A role or password change, or removing the user, ends their tokens. The server machine itself gets tokens as `admin`.
- **Names and passwords** follow the Site Manager's rules, and its words come back in the `400`: user names of letters, digits and `. _ - @`; passwords (users' and the site password) of 8 characters or more. `admin` is the built-in administrator, not a user name (its password is the site password).
- **Audit** (`GET /site/audit`), never a PIN, password or token: every change through this API with who, which client and from where. Changes and tokens the Site Manager carries out are its own entries (`source: "siteManager"`, IDN's action names such as `approve`, `join_code`, `token (host)`), with the client and address this server passes it; this server's own entries (`source: "vesper"`) are sign-ins, unlocks (right, wrong, locked out), locks, the settings and requests it refused before they reached the Site Manager. The Site Manager's also has machines typing codes and changes made on its own HTTPS API.

| Route | |
|---|---|
| `GET /api/v1/site` | `SiteStatus`: `name` (the site's name: Vesper's, an IDN site has none; the server's name until set) and `nameSet`, enabled, running (`error` why not; `apiError` why it runs without its API), `settingsDamaged` (started from a damaged `site.json`, until the access is set again), `noAdminUser` (access `users` without any admin user), joinMode, pairingOpen, siteId, ports, `you` (`SiteSession`), revision, `membership` |
| `PUT /api/v1/site/name` | `SiteName {name}` → `SiteName`: names the site (trimmed, 1–60 characters, no control characters; `400` otherwise). Admins. Also the server machine without a key while the site was never named, even under `--no-trust-localhost` (a request from loopback, addressed to a local host name, not a web page from elsewhere: the Launcher's first-run setup); once named, `403` for it. Audited (`siteName`), refusals too |
| `GET/PUT /api/v1/site/settings` | `SiteSettings {enabled, joinMode, access, pin?}` (responses: `pinSet`, never the PIN) with `ETag` / `If-Match` (admins); `409` with `current` on a stale revision; `enabled` only changes by joining or leaving another site (`409` otherwise) |
| `GET/POST/DELETE /api/v1/site/session` | who this client acts as (`SiteSession`); sign in `SiteSignIn` (`users`; 401 wrong; 5 tries a minute per address); sign out and lock |
| `POST/DELETE /api/v1/site/unlock` | unlock a session with the admin password `AdminUnlock {password}` → `SiteSession` with its `session` token (`operatorPcs`; `401` wrong, `429` locked out, `409` another setup); lock again (`204`) |
| `GET /api/v1/site/join-requests` | `JoinRequestInfo[]` (with the comparison `code`, `byCode`) |
| `POST /api/v1/site/join-requests/{id}/approve` (`ApproveJoin {name?}`: the machine's name in the site instead of the one it asked with; its certificate is issued under it, so the device list shows it), `…/deny` | `204` |
| `POST /api/v1/site/pairing` (`OpenPairing {seconds?}`), `DELETE /api/v1/site/pairing` | open / close the approval window |
| `GET/POST /api/v1/site/join-code` | the site code `JoinCodeInfo` (`404` none) / a new one (`201`) |
| `GET /api/v1/site/join-codes`, `DELETE /api/v1/site/join-codes/{id}` | the codes waiting / take one back |
| `GET /api/v1/site/devices`, `GET/DELETE /api/v1/site/devices/{fingerprint}` | `SiteDevice[]`, the Site Manager's view of each machine: `health` (`online`, `needsAttention` + `reason`, `offline` + `lastSeen`, `restarting`, `updating`, `removed`), `problems` (what needs attention: IDN's `problem` name, `level`, `text`, `fields`), `faults` (`{errors, warnings}`: how much `…/faults` lists for a Vesper server of the site, without what is acknowledged: this server's own now, another's asked at most every 30 s while somebody reads this list; absent for any other machine, offline, or not known yet), the IDN `version` its Node runs, `pc` (the `SitePc.id` of the PC it is, when it joined at its Launcher's pairing: a client lists the two as one machine), its `services` as its Node last reported them (`DeviceService {id, name, state}`: `id` is what `…/restart` takes; `state` is IDN's word, `running`, `starting`, `restarting`, `failed`, `off`, `unset`, `unsupported` or `no_session`; empty when no Node has reported), services `restarting`, `updating`; `updateManagedBy` (the application carrying its IDN Node, its release product: `vesper` where a Vesper server hosts it, `vesper-mosaic-display`; it installs the machine's updates; absent: no carrier reported); `nodeStartedAt` (RFC 3339, when its Node last started; absent when no Node has reported) and `machine` (G9, `SiteDeviceMachine {cpu?, cpus?, gpus, os?, osVersion?, kernel?, bootedAt?, memoryTotal?, memoryFree?, reportedAt?}`, bytes for memory, as its Node last reported: an idle Node reports every 30 s, so `memoryFree` can be that old (its live figures, uptime, CPU, clock and its last report's time, refresh about every 10 s since IDN Beta21; `lastSeen` of a machine online is now: online is the Site Manager's connection, never judged from a report's age); absent for a device whose Node doesn't report it, an older Node or none, and anything its system doesn't say is left out, never zero); `builtIn: true` (absent otherwise) marks the Codex's own membership of its site, part of Vesper: Oriel shows it as "Codex (built-in)" with no remove action, and `DELETE` answers `409` for it (it would only join again at the next start); `connections` (IDN's machine list: how it reaches the Site Manager now, `lan` (its trust connection) and/or `link`; absent while offline; `link` once remote access is on: see [Remote access](#remote-access)); `idnCompat` (`ok`, `tooOld`, `tooNew`, `unknown`: its `version` against the Site Manager's own series by IDN's rule, `0.4.0` to `0.4.x` for IDN 0.4; absent without a version); `relay: true` (absent otherwise) marks a pairing relay (below) / one / Remove |
| `POST /api/v1/site/devices/{fingerprint}/link-test` | Operators and admins: a link test of a machine reached over the site's link (IDN's `link_test`: down then up, each at most 16 MiB or 5 s, at bulk priority, judged on the site's `link_need`) → `SiteDevice`, its `link.test` running (`state` `running` → `done` / `failed`, `startedAt`, `endedAt?`, `maxBytes`, `maxMs`, `needUpKbps`, `needDownKbps`, `up?` / `down?` `{kbps?, bytes, ms, limitedBy}`, `enough?`, `error?`). The end comes as `site_link_tested` (devices refetched). `409` "Busy: try when it is idle (…)" while a test of it runs, two run on the site, or the link carries over 2 Mbit/s either way; `409` when it isn't on the link now. Each device on the link has `link` (`DeviceLink {machine, transport, rttMs?, upKbps?, downKbps?, upLossPct?, downLossPct?, sampledAt?, slow?, slowSince?, test?}`: the traffic each way over the last sample, not what it could carry; `slow`: IDN's reasons `rtt`, `loss`, `test_up`, `test_down`; `site_link_slow` as it starts and ends) |
| `GET/PUT /api/v1/site/link-need` | `SiteLinkNeed {upKbps, downKbps, rttMs, lossPct}`: what the site needs of a machine's link (IDN's `link_need`; defaults 0, 0, 500 ms, 5 %; 0: not judged); `503` while the site's link doesn't run here. `PUT` (admins) `SiteLinkNeedPut`, those given change (audited by the Site Manager) |
| `GET/POST /api/v1/site/off-site-joins`, `DELETE /api/v1/site/off-site-joins/{id}` | Admins. Off-site first join: an IDN join token (`IDNJ1-…`) with which a machine outside the site's network **asks** to join the site over its link (`idn-node join --token`, an Android display's `joinWithToken`, the Vesper Launcher's join step). Always IDN's token that waits (`mint_token_waiting`): the machine gets no certificate and nothing of the site until an admin approves it. `POST` `OffSiteJoinMake {name?, hours?}` (1–168 hours, default 24; `name`: the name it joins as, ≤ 64) → `201 OffSiteJoinMade {join, token, qrSvg}`: the token this once (never listed, logged or in the audit); `409` "Set up remote access first …" while remote access has no public address; `503` while the site's link doesn't run here. `GET` → `OffSiteJoin[] {id, name?, createdAt, expiresAt, state (waiting: unused; asking: a machine asked and waits for an answer; used: the machine was approved; refused; expired: unused), usedBy?}`, newest first. One machine may ask with a token. The machine's request is listed in `GET /api/v1/site/pairings` as `j<n>` with `askingToJoin` and `offSiteJoin` (the token's name, else its id), from IDN's events (`siteEvent` `join_waiting`, `detail.pairing`; its end `join_waiting_ended`, `detail.admitted`). Approve (`{role?}`) admits it: it joins within seconds; deny refuses it (the reason isn't passed on: IDN tells the machine it was refused); unanswered for an hour (`SiteConfig::offsite_ask_life`, as long as a Vesper Launcher asks) it is refused (`key_request_cancelled`). `DELETE` takes an unused token back, or refuses the machine asking with it (`409` once used or refused). Made and taken back are audited (`offSiteJoinMade`, `offSiteJoinRevoked`, by id); `siteChanged joinCodes` follows. Admitted, the machine carries the tag `vesper-offsite-join`, which opens one link service only, `vesper.pairing` (`LINK_PAIRING_SERVICE`): the Vesper API's pairing routes (`GET /server`, `POST /pair`, `GET`/`DELETE /pair/{pairingId}`), every other request `403` whatever key it shows. Its Vesper Launcher pairs over it (a Launcher's pairing only): approved when it asked, it is paired at once with the role chosen then (by that admin); its link machine is tagged `vesper-pc=<its row>` instead (no `linkToken` in the answer) and opens `vesper.api` like any paired PC. Should that approval be gone (a restart, over 10 minutes), its request waits for an approval as any other. The token never lets a machine in by itself |
| `POST /api/v1/site/devices/{fingerprint}/allow` | let a removed or denied machine ask again |
| `POST /api/v1/site/devices/{fingerprint}/relay` | `SetDeviceRelay {on}` (admins): mark the machine a pairing relay, or not; `204`; `409` for the built-in Codex, to mark a removed machine, or to mark a machine that isn't a Vesper box (an app named `<name> (Vesper)`; Oriel offers Relay on only for those). The mark comes off any machine. Kept as set: the site's server never marks it again by itself |
| `POST …/identify` (`IdentifyDevice`), `…/restart` (`RestartDevice {service}`), `…/logs` | on machines running an IDN Node (`409` otherwise) |
| `GET …/logs`, `GET …/logs/{snapshot}/{file}` | `LogSnapshot[]`; a log file as text |
| `GET /api/v1/site/users`, `PUT/DELETE /api/v1/site/users/{name}` | `SiteUser[]`; add / change (`PutSiteUser`, `If-Match`); remove |
| `PUT /api/v1/site/password` | `SetSitePassword`: the built-in administrator's password (it also opens the Site Manager's HTTPS API) |
| `POST /api/v1/site/tokens`, `DELETE /api/v1/site/tokens/{user}` | `IssueToken` → `IssuedToken` (`201`, shown once); withdraw a user's tokens |
| `GET /api/v1/site/pairings` | `PairingRequest[]`: clients waiting for approval, here and relayed, and machines asking off site to join (`askingToJoin`, ids `j<n>`) |
| `POST /api/v1/site/pairings/{id}/approve`, `…/deny` (`DenyPairing {reason?}`) | `204` (admins); `404` when no longer waiting |
| `GET /api/v1/site/api-keys` | `SiteApiKey[]`: the site's named keys (empty at a server that isn't the site's) |
| `DELETE /api/v1/site/api-keys/{id}` | `204`: a named site key revoked on every machine (admins) |
| `GET /api/v1/site/membership` | `SiteMembership`: this server in another server's site |
| `POST /api/v1/site/join` | `JoinSite {server?, code?}` → `SiteMembership` (admins; `409` while this site has other machines, or already in another) |
| `POST /api/v1/site/leave` | `204`: leave it; this server runs its own site again (admins; `409 siteRunHere`, with `site {siteName, serverName}` beside `error`, when it runs its own site and is in no other, `409 conflict` when it runs none) |
| `GET /api/v1/site/audit?n=200` | `SiteAuditEntry[]`, newest first |
| `GET /api/v1/site/events?n=200` | the newest `SiteEvent`s |

Changes answer `503 unavailable` while this server isn't running the Site Manager (for a server in another site: make them at that site's server). A Site Manager that should run but didn't start (its ports in use at boot: `GET /site` says so in `error`) is tried again every 15 seconds, and when the site settings are saved with `enabled: true`; once it runs, `siteChanged status`. When only its API (admin panel) port is taken, it starts without the API: `running: true`, no `apiPort`, and `apiError` says why (no other port is tried). Discovery and the site's authority run, but what needs the API (pairing a client, API keys, changes run as a site user) answers errors until a start with the API port free (the next server start); Vesper Site Manager shows `apiError` as a warning.

On the WebSocket, `{"type":"siteEvent","event":{…}}` carries a typed `SiteEvent` (`name`, `level`, `text`, `at`, and `fingerprint`, `machine`, `address`, `requestId`, `codeId`, `triesLeft` where they apply). They are the Site Manager's typed events as they happen, with its names (`SiteEventName`): `join_requested`, `join_cancelled` (a request left the list: withdrawn, answered, or approved with the approval not saved), `device_joined`, `device_online`, `device_offline`, `join_denied`, `join_refused`, `join_withdrawn` (a machine approved by code withdrew), `join_failed` (approved, but the site couldn't keep it, `detail.reason`: it isn't in the site and may ask again), `device_revoked`, `join_code_used`, `join_code_wrong` (`triesLeft`), `join_code_burned` (`detail.replaced` when a newer code took its place), `join_code_expired`, the machines' own as their IDN Nodes report them (`already_in_site`, `site_manager_unreachable`, `revoked`, `two_sites`, …) and what needs attention on them; `key_requested` (a client waits for approval: `detail.pairing` its id, `machine` the server it asked at), `key_request_cancelled` (one ended unanswered), `device_left` (a machine left by itself); plus this server's own, for codes issued and taken back through this API (`join_code_issued`, `join_code_cancelled`) and for pairings waiting at this server (`key_requested`, `key_request_cancelled` with `p<n>` ids). Show the `text` of a name you don't know. `{"type":"siteChanged","parts":["joinRequests","devices"]}` says which lists to refetch (`status`, `joinRequests`, `joinCodes`, `devices`, `users`, `membership`, `pairings`, `apiKeys`, `phones` (`GET /phones`), `mosaic` (`GET /mosaic`: the display boxes, their screens and the channels), `signage` (`GET /signage`), `remoteAccess` (`GET /site/remote-access`), `cloudBackup` (`GET /site/cloud-backup`), `alerts` (`GET /site/alerts/acknowledged`), and `session` when an unlock ended by itself or the access level changed: refetch `GET /site/session`).

### Remote access

The site's machines and apps reaching the site's server over IDN's link (the Site Manager's link component), on the LAN and, with remote access, from off site. Everything that reaches the site from off site is **off by default**. Every paired PC reads it (Vesper Site Manager ▸ Remote access shows it read-only to those who may not change it); admins change it (`403` otherwise), audited as `remoteAccess`; the plan and what comes next: `docs/REMOTE-ACCESS-PLAN.md`.

- **The Site Manager owns remote access** (IDN's remote access setting, idn-site-manager §SM.17.2, kept in the site's store, its tokens in a private file of its own): Vesper reads and sets it through IDN's host API and keeps no copy. `RemoteAccessSettings` is the whole setting; a `PUT` sets all of it (a part left out is off), each Site Manager part at once (no restart; IDN checks the whole setting first and changes nothing when a part is wrong: `400` with IDN's words).
  - **The door:** the link's QUIC port, UDP **29206**, is the site's one way in from outside (the machines' link, IDN Voice and site media); the link's HTTP port **8080** carries the WebSocket link `/idn/link` (what a TLS proxy or a tunnel points at; `GET /healthz`). A machine links over the WebSocket first and moves to QUIC by hole punching or through a forwarded port.
  - `quicPublic`: the door as forwarded by hand on the router, a list in the order machines try it (5 s each: put the address most machines reach first), at most 8 (`REMOTE_ACCESS_MAX_QUIC_PUBLIC`), no address twice. Each `host:port`, or `*:port`: the Site Manager's own public address as STUN learns it, with that port (a port forwarded on a home connection whose address changes). Port 1–65535; a single string is refused (`400`).
  - `stun`: the STUN servers for hole punching (empty: no hole punching; the answer's `stunDefault` are IDN's own, what Oriel uses when the switch is on and none is typed).
  - `portmap`: ask the router to forward the door's port (PCP, NAT-PMP, UPnP IGD).
  - `ddns`: the built-in **DDNS** updater (`provider` `off`, `dyndns2` with `server` and `user`, `cloudflare`, `duckdns`; `hosts`, `ipv6`, `checkSeconds`, 0: IDN's default 300) keeps names on the public address a STUN server sees.
  - `tunnel`: behind carrier-grade NAT nothing from outside reaches the site (`status.cgnatSuspected` with `cgnatReason`): the **Cloudflare Tunnel** (`mode`: `quick`, a throwaway `trycloudflare.com` name for trying; `token`, a tunnel made in Cloudflare's dashboard with its public `host`, pointed at `http://localhost:8080`). It runs `cloudflared`, which isn't bundled: the Vesper Launcher installs it (the official Cloudflare build, checked against Cloudflare's published SHA-256) while the Site Manager runs a tunnel and keeps it updated (the server notes the tunnel for it in `machine/remote-access-tunnel.json`); IDN finds it by `IDN_CLOUDFLARED` or the `PATH` (Windows: also its installer's folder) (`status.cloudflaredInstalled`; Oriel says "cloudflared not installed").
  - `siteMedia` (`SiteMediaSettings {on, limitMbps?, groups?, sound?}`): remote sites' and off-site machines' media through the door (IDN's media gateway); Oriel shows the switch and sends the rest back as read.
  - **Tokens** (the DDNS token: dyndns2's password, Cloudflare's API token, DuckDNS's token; the tunnel's token) are write-only: `token` in a request sets one; absent (or blank) keeps the one set (IDN's rule; there is no "clear"); answers say `tokenSet`. They are the Site Manager's (under `machine/site-manager/`), never in a Vesper file, an answer or a backup.
- **Vesper's own** (what IDN takes only as start settings of the link; kept in `machine/link-start.json`, not backed up): `publicUrls` (at most 16, the tunnel's counting as one), what machines are given, `idn://host:29206` and `wss://host/idn/link` (use a DNS name), and `portmapGateway` (the router's IPv4 address for PCP / NAT-PMP when it isn't the default route's). A change of either starts the site's Site Manager again, just after the `PUT` is answered (the answer may travel over the link it restarts): the answer says `restarting: true` and its `status` is still the link's before the restart; linked machines and apps reconnect within seconds; `siteChanged` `remoteAccess` and `status` once it runs again.
- Without the site's Site Manager here (the site off, this server a machine of another server's site) or without its link, `GET` and `PUT` answer `503`. Vesper's own files from before (`machine/remote-access.json`, `machine/remote-access-secrets.json`) are deleted when the server starts (beta: no migration; set remote access again).
- **The link runs whenever the site's Site Manager runs here** (owner: one path everywhere, the LAN included): `status.running` is the link; machines are given the public addresses, then the server's LAN addresses while there is room (`idn://<LAN IPv4>:29206`, `ws://<LAN IPv4>:8080/idn/link`; one place is kept for a tunnel's), and with nothing set nothing reaches the internet (no STUN, port mapping, DDNS or tunnel).
- **PCs on the link:** a Launcher's pairing answer carries `linkToken` (`PairResponse`); the Launcher joins the site with it as a machine tagged `vesper-pc=<pc id>` (`LINK_PC_TAG`), keeps one link per PC (the server's LAN address it paired with first, `LINK_HTTP_PORT` / `LINK_QUIC_PORT`), and runs a local proxy for the PC's apps: `GET /launcher/v1/link` → `LauncherLink {proxy?, enrolled, connected, transport?, address?, error?, site?, serverId?, pairAgain, nodeEndpoint?}` (`nodeEndpoint`: the IPC endpoint of the IDN Node the Launcher hosts for the link, where the PC's apps receive IDN media through it; absent when the link is the machine's Node another Vesper program hosts), `proxy` `http://127.0.0.1:5559` (`LINK_PROXY_PORT`; any free port when that one is taken), each connection one stream to `vesper.api` (HTTP and WebSocket as they are). The token is kept with the Launcher's keys (`site.json`, owner only) until the PC has joined, so a Launcher restart in between still joins; it lives an hour. A PC in a site with app keys but no link and no token (paired before the link existed, or its token expired) gets `pairAgain`: the Launcher's window and the apps say "Pair this PC again to connect" (no migration). Removing the PC (Vesper Site Manager ▸ Devices) revokes its machine: its link closes.
- **The apps through the link** (Oriel, Transept, Cantor; `ServerLink` in `@vesper/client`): every request and socket for the site's server this PC's Launcher is linked to (the handoff's `baseUrl`, or a server answering with its `serverId`) goes to `LauncherLink.proxy`, never to the server's address, the LAN included; the server's own address is what the apps show and remember. The app's own key goes with each request as before; the server sees the request as the PC's machine over the link (`LinkPeer`) and finds the key's PC row and role as over TCP. Through the proxy WebSockets (events, previews, meters, monitor, headphones, talkback) carry text and binary frames as they are; a dropped link ends them and the app's socket reconnects through the proxy once the link is back. While the link isn't up (the Launcher starting, linking, the link down, no Launcher answering) the connect screen shows one state, "Waiting for the Launcher's connection to <site>", and connects by itself when it is; connected, the app's reconnect banner says the same. Servers that aren't the Launcher's site server (another site's, a show box), the browser build and dev builds against a stub server are reached at their address. The shell command `launcher_link` asks the Launcher (its local API refuses web pages).
- **The site's machines on the link:** a display box or a Vesper server that is a machine of the site is enrolled on the link by the site's server: an enrolment token (one hour; at most one per two minutes while the machine isn't on the link) tagged `vesper-machine=<its fingerprint>` (`LINK_MACHINE_TAG`), the server's LAN link addresses first, handed to a display box with `POST /api/v1/link` `{token}` on the box's API (`BoxLink` → `BoxLinkState {enrolled, connected, error?}`, site token required, never on the loopback port) and to a Vesper server in its presence answer (`linkToken`, the Codex's `vesper.codex.presence`, for the Node it names as `node`). Its IDN Node joins with it (`LinkHandle::enrol`). Removing the device (Vesper Site Manager ▸ Devices) revokes its link machines.
- **The Codex over the link:** the link service `vesper.codex` (`LINK_CODEX_SERVICE`): served in-process by the site's server to machines tagged `vesper-machine`, and offered by the Node of a Vesper server that is a machine of the site. One request per stream, framed (each frame a big-endian `u32` length then its bytes, at most 16 MiB): the opener sends `{"v":1,"kind"}` then the payload, the server answers `{"v":1,"reply":"ok"|"error"|"unknown"|"refused","error"?}` then the payload and ends the stream. The kinds and their JSON are the Codex's `channel/1` ones. Not used by the Codex's clients yet (they still speak `channel/1` on the LAN; see `docs/REMOTE-ACCESS-PLAN.md`, L3b).
- **A display box's API over the link:** the link service `vesper.mosaic` (`LINK_MOSAIC_SERVICE`), offered by the box's Node: HTTP/1.1 on the stream (one request per stream, `Connection: close`), the same calls and site tokens as on its HTTPS port. The site's server makes every call to a box there, through its Site Manager (control calls in IDN's normal stream class, files, `PUT media/…` and slideshow stills, in bulk); only `POST link`, the token the box's Node joins the link with, goes to the box's address over HTTPS. A box not on the link yet reads as not reachable, its `problem` "the box isn't on the site's link yet" (joined but not connected: "the box isn't connected to the site's link yet"); the next read tries again.
- **The Vesper API over the link:** the link service `vesper.api` (`LINK_API_SERVICE`), open to machines tagged `vesper-pc` only. A stream opened to it carries HTTP/1.1 (WebSocket upgrades too), answered in-process by the server's own API. Such a request is never the server machine's own (`--trust-localhost` doesn't apply): it needs a paired client's key, as over TCP. Its peer address is a stand-in made from its machine (a unique-local IPv6 address, `fd` and the fingerprint's first 7 bytes, `::1`), so the per-address limits (pairing tries, passwords) count per machine.

| Route | |
|---|---|
| `GET /api/v1/site/remote-access` | `RemoteAccess {settings, status, stunDefault}` with `ETag` (any paired PC; never a token; `503` without the site's Site Manager). `status` (`RemoteAccessStatus`, as the Site Manager reports it): `running`, `error`, `httpPort`, `publicUrls` (given to machines now: the settings', the tunnel's, the LAN's), `services` (`ServicesReach {machineLink, voice, siteMedia}`, each `OffSiteReach`: `yes` on the door's UDP port, `viaWebsocket` only over HTTPS (slower), `no` not from off site), `siteMedia` (`SiteMediaState {on, running, error?}`), `publicIp` / `publicIpV6` (as STUN saw it), `punched` (the door's public `ip:port` STUN saw: what hole punching offers), `stunError`, `cgnatSuspected` + `cgnatReason`, `mapped` + `mappedVia` + `mappedUntilMs` (the router's forwarded address, how and until when) / `portmapError`, `ddns` (`DdnsState`: the address last sent, when, the error), `tunnel` (`TunnelState`: its address, `connected`, `restarts`, the error), `cloudflaredInstalled`, `machines` (`LinkedMachine[]`: linked now, `transport` `quic` / `websocket`, `address`, `via` `lan` / `internet` / `tunnel`, `quicVia`, `quicError`, `rttMs`) |
| `PUT /api/v1/site/remote-access` | `RemoteAccessSettings`, the whole setting → `RemoteAccess` (admins; `If-Match`, `409` with `current` on a stale revision; `400` with what is wrong: Vesper's own part (an address that isn't a link address or given twice, more than 16 with the tunnel's, a router address that isn't IPv4) or the Site Manager's refusal in its words; `503` without the site's Site Manager) |

### Cloud backup

The site's backups, the media library and recordings copied off site each night (Vesper Site Manager ▸ Cloud backup), done entirely by IDN's Site Manager and each machine's Node with rclone v1.76.1 (packaging: `docs/PACKAGING.md`, "Cloud backup: rclone"). Where copies go is a [storage location](#storage-locations), named by its id in `settings.location`. Admins only (`403` otherwise), audited as `cloudBackup`, `cloudBackupNow`, `cloudBackupVerify`, `siteBackups`; `siteChanged` `cloudBackup`. Vesper checks first (`400`): hours 0–23, `keepDays` up to 3650, `overdueDays` up to 365, a location when on. Copies are plain files, `<folder>/<job>/<machine>/current`, removed and replaced files under `…/removed/<date>/<HHMMSS>` for `keepDays`. `locationError` says why the location set can't be used (removed, or its sign-in can't be read on this server).

**Site backups** (`siteBackups`, `SiteBackups {on, everyHours, keep, passphraseSet, lastAt?, lastError?}`): the site's settings, machines and keys in one encrypted file, made on a schedule in the Site Manager's `backups` folder and sent on by the `site` copy. A new server needs one, and its passphrase, to take a lost one's place. They need a passphrase first (at least 8 characters); it is never answered nor written in plain.

**Alerts.** IDN watches every copy: a job whose last run failed and none has finished since is `failing` (with `failedAt` and `lastError`); one with no finished copy for `settings.overdueDays` days (default 2, 0: never) is `overdue`. `lastError` stays after a later good copy: only `failing` says it fails now (Oriel shows the old one small and grey). `locationFailed`: the storage location couldn't be used, and its own state says why; `held`: held back while a restore brings its files. A failing or late copy that no machine's answer lists (a machine not heard from since the server started) is added to that machine's jobs with only those marks, so it is never left out. IDN's events `cloud_backup_failed`, `cloud_backup_overdue`, `cloud_backup_verified` and `cloud_backup_verify_failed` (each again later with `over: true`) are in the site's events and push `siteChanged` `cloudBackup`. Oriel shows a failing copy in red and a late one in amber on its job and machine, one banner at the top of Vesper Site Manager ▸ Cloud backup and a dot on that tab.

**Test my backup** (`POST …/verify`): IDN reads the copies in the remote back without restoring them, all of them or one job's and/or one machine's (`CloudVerifyStart {job?, machine?}`, `machine` its fingerprint or its folder's name). Every byte is read at the location's speed cap, so on a large library it takes as long as a download. The answer comes at once; `verify.running` (`CloudVerifyRunning {started, done, of, copy?}`) follows it, then `verify.last` (`CloudVerifyReport {ok, started, tookMs, stopped, error?, copies, failed, checked, bytes, missing, mismatched, unreadable, notCopied, results}`), each copy a `CloudVerifyResult {job, machine, folder, ok, checked, missing, mismatched, unreadable, notCopied, missingPaths, mismatchedPaths, unreadablePaths, notCopiedFiles, error?}` whose lists hold at most 50 each (the counts may be larger). `notCopiedFiles` (`CloudNotCopied {path, reason}`): files with no copy, as the location takes their name for another file's (they differ only in upper and lower case).

| Route | |
|---|---|
| `GET /api/v1/site/cloud-backup` | `CloudBackup {settings, program, locationError?, nowAt?, siteBackups, machines, verify}`: `program` (`CloudProgram {installed, needed, problem?, running}`, rclone here as IDN finds it: `IDN_RCLONE` or beside the program; `needed`: the location is reached through it, which a folder and S3 storage are not), `machines` (`CloudMachine[]`, this server first: `name`, `here`, `online`, `folder` (its folder name under each job), `holds` (what it has to copy), `jobs` (`CloudJob {name, folder, running, held, locationFailed, lastOk?, lastError?, failing, failedAt?, overdue, bytes, files, retryAt?, warning?, note?}`; `note` e.g. "nothing to copy: …"), `problem`), `verify` (`CloudVerify {running?, last?}`: the read-back check, above) |
| `PUT /api/v1/site/cloud-backup` | `CloudBackupPut {on, location, folder, fromHour, toHour, keepDays, overdueDays?, site, library, recordings, programSettings, holdBackPercent?}` → `CloudBackup`; `overdueDays` (0–365) and `holdBackPercent` (0–100) absent: the ones set stay. |
| `PUT /api/v1/site/cloud-backup/site-backups` | `SiteBackupsPut {on, everyHours, keep, passphrase?}` → `CloudBackup`; `passphrase` absent: the one set stays |
| `POST /api/v1/site/cloud-backup/now` | A copy now, here and on every machine → `CloudBackup` (`503` with IDN's words while the location needs rclone and it is missing) |
| `POST /api/v1/site/cloud-backup/verify` | `CloudVerifyStart {job?, machine?}` (or `{}`: every copy) → `CloudBackup` at once, its `verify.running` set; the report follows in `verify.last` (refused in IDN's words, e.g. while rclone is missing) |

### The media library in the cloud

For a server with a small disk: the media library is kept in one of the storage locations below, and
the server keeps only what is needed soon (`docs/CLOUD-LIBRARY-PLAN.md`). Off by default. Admins
only, on the server that has both the site and the media library (`409`/`503` elsewhere), audited.

| | |
|---|---|
| `GET /api/v1/site/cloud-library` | `CloudLibrary {state, location, keepFreeGb, recordings, here, both, cloud, up, down, paused, free?, problems, takeOver}`: `state` `off`, `on`, `bringingBack` (turned off, files coming back), `copiesLeft` (all here, the copies in the cloud still there) or `deleting`; `here`, `both`, `cloud` `{items, bytes}`: files only on this server, in both places, only in the cloud; `up`, `down` `{waiting, name?, done, total}`; `paused`: nothing is sent during a service, a recording or a stream; `problems`: sentences to show; `takeOver`: this server was restored from another one's backup and hasn't replaced it yet |
| `PUT /api/v1/site/cloud-library` | `CloudLibraryPut {on, location, keepFreeGb, recordings}` → `CloudLibrary`. `409` when another location is named while files are in this one, and when it is turned off and what is only in the cloud doesn't fit on the disk |
| `POST /api/v1/site/cloud-library/delete-copies` | In `copiesLeft`: the copies in the cloud deleted, each file here read first → `CloudLibrary` at once (`deleting`, then `off`); `409` otherwise |
| `POST /api/v1/site/cloud-library/take-over` | This server replaces the one its library came from: that one's files in the cloud are its own from now on, and may be deleted. No undo → `CloudLibrary`; `409` when there is nothing to take over |

A file only in the cloud has `availability` `cloud` and the library state `cloud`, then `copying` with
`percent` while it comes back. Using it (a cue, an opened playlist) brings it back, before the others.

### Storage locations

The places outside the server where files are kept, each set up once under a name (Vesper Site Manager ▸ Cloud backup, "Storage"): Google Drive, S3-compatible storage, a network share (SMB), a folder on the server (used by the server only) or any rclone remote. Admins only, audited as `storageAdd`, `storageChange`, `storageRemove`, `storageTest`, `storageDriveStart`, `storageDriveFinish`, `storageHold`, `storageRecovery` without any sign-in; `siteChanged` `storage`. Sign-ins go in and never come out: an answer has no secret, password, token or rclone connection string, an S3 access key only by its last characters (`…7890`) and `signInSet`. IDN's events `storage_location_failed` (one per outage) and `storage_location_working` are in the site's events; their error texts go to admins only. After a machine is removed from the site, change the location's keys (each machine that copies holds them).

| Route | |
|---|---|
| `GET /api/v1/site/storage` | `SiteStorage {locations, hold}`: `locations` (`StorageLocation {id, name, remote, limit, state, error?, lastOk?, nextRetry?, free?, usedBy}`, by name; `state` as on this server: `ok`, `neverUsed`, `failing`, `notMounted`, `notThere`, `refused`), `hold` (`StorageHold {mode, limit?, liftsAt?}`) |
| `POST /api/v1/site/storage/locations` | `StorageAdd {name, remote, limit}` → `StorageChanged {id, storage}`; `remote` (`StorageRemoteSet`: `kind` `folder` / `s3` / `smb` / `rclone`, with its sign-in); Google Drive only by signing in; `limit` as rclone writes it (`5M`, `625K`, empty: none), for each machine |
| `PUT /api/v1/site/storage/locations/{id}` | `StorageChange {name?, remote?, limit?, moved}` → `StorageChanged`: what is given changes; a sign-in left empty in `remote` stays, unless the kind or the server changes; another place while it is in use needs `moved: true` |
| `DELETE /api/v1/site/storage/locations/{id}` | Taken off the list, its files left alone → `SiteStorage`; refused while something uses it |
| `POST /api/v1/site/storage/locations/{id}/test` | A small file written, read back and removed → `SiteStorage` once done (up to a minute or so) |
| `POST /api/v1/site/storage/drive/start` | `StorageDriveStart {clientId?, clientSecret?}` (the church's own Google client, optional) → `StorageDriveUrl {url}`: Google's page, to open in the person's browser |
| `POST /api/v1/site/storage/drive/finish` | `StorageDriveFinish {url, name?, id?, limit?, clientId?, clientSecret?}`: the address the browser ended on (`http://127.0.0.1:53682/?state=…&code=…`), pasted back → `StorageChanged`: a new location `name`, or `id` signed in to again |
| `PUT /api/v1/site/storage/hold` | `StorageHoldSet {mode, limit?, liftAfterS?}` (`paused`, `slow`, `normal`): transfers of the whole site during a service → `SiteStorage`; lifts by itself after `liftAfterS` (60 to 604800, 6 hours when absent) |
| `PUT /api/v1/site/storage/auto-pause` | `StorageAutoPause {on}` (on by default) → `SiteStorage`: transfers are paused by themselves while a service is on the site's server (it streams or records, or a client put something live in the last hour; 10 minutes once the screens are clear) and go on after it. Never while a restore brings media back, at most 8 hours for one service, and what an admin sets with `hold` wins. `hold.auto` says a pause is this one |
| `POST /api/v1/site/storage/recovery` | `StorageRecovery {passphrase}` → `StorageRecoveryFile {name, data}` (base64): every location with its sign-in, encrypted, for a new server that takes this one's place |
| `POST /api/v1/server/cloud-restore/look` | `CloudRestoreLook {place}` → `CloudRestoreFound {servers}` (admins): the servers whose copies a place holds. `place`: a recovery file with its passphrase (`location`: which of its storages, when it holds several), a `remote` with its sign-in, or `drive: true`, the Google Drive signed in to below (`field: "drive"` while there is none); nothing of it is kept |
| `POST /api/v1/server/cloud-restore/drive/start` | → `StorageDriveUrl {url}` (admins): Google's page, for a restore without a recovery file; one not finished in 15 minutes is let go of |
| `POST /api/v1/server/cloud-restore/drive/finish` | `CloudRestoreDriveFinish {url}`: the address the browser ended on → `{}`; the sign-in stays on the server, in memory, for `place.drive` |
| `POST /api/v1/server/cloud-restore` | `CloudRestoreStart {place, from, passphrase, sitePassphrase?}` → `CloudRestore` at once: on a new server, the lost one `from` brought back from its cloud copy (without `sitePassphrase`, the site's own backup is tried with the other passphrases given). Its steps: `backup`, `site`, `library`, then `restart` (restart the server), `media` (it is the lost server; its media comes while it is used) and `done`; `failed` with `problem`: start it again |
| `GET /api/v1/server/cloud-restore` | `CloudRestore`: how far it is; while the media comes, `itemsHere` of `items` and `bytesOwed`; `problem` meanwhile: what it waits for (tried again by itself) |

<a id="site-phones"></a>
### The site's phones

People's phones, paired **once, with the site**, for every program that has something for them
(today the sound desk's in-ear mixes and talkback, [Cantor ▸ Phones](#cantor-phones)). They
answer whether the desk runs or not. Vesper Site Manager ▸ Devices looks after them; Cantor | Live
adds one too. No phone app exists yet. A tablet's or phone's **browser** is paired the same way
(`kind: browser`): it needs no app, plays no sound and sets the mix of a musician's radio pack
([In-ear packs](#in-ear-packs)).

| Route | |
|---|---|
| `GET /api/v1/phones` | `Phone[] {id, name, user, kind: phone\|browser, state: pending\|active\|archived, createdMs, pairedMs?, codeExpiresMs?, expiresMs?, onExpiry: archive\|delete, model?, lastSeenMs?, connected, mixes, packs}`, by name, archived ones too. `connected`: a program has it on now; `mixes`: the in-ear mixes it was given in Cantor \| Live (`PhoneMix[] {mix, name}`), `packs`: the in-ear packs it may set (`PhonePack[] {bus, name}`; both `null`: not known now, the desk isn't running) |
| `POST /api/v1/phones` | `AddPhone {name?, kind?}` (operators; no `kind`: a phone; no name: "New phone N", "New browser N") → `PhonePairing {phone, code, link, qrSvg, expiresMs}`; `409` with 64 phones |
| `POST /api/v1/phones/{id}/code` | a new pairing code → `PhonePairing`. Operators for a phone that never paired, else admins: the phone paired before stops at once, and the next one takes its place, name and mixes |
| `PATCH /api/v1/phones/{id}` | `PatchPhone {name?, expiresMs?, onExpiry?}` (admins; `expiresMs: null`: no date) → `Phone` |
| `POST /api/v1/phones/{id}/archive`, `…/reactivate` | (admins) off and kept; on again with the credential it had (a passed date is taken off; `409` for one that isn't archived, or has no credential: give it a new code) → `Phone` |
| `DELETE /api/v1/phones/{id}` | (admins) removed from the site, and so from every program → `204` |
| `POST /api/v1/phones/enrol` | `PhoneEnrol {code, model?}` (the phone; no key) → `PhoneEnrolled {phoneId, name, kind, credential}`; a wrong, used or expired code `403`, more than 5 wrong a minute from one address `429` |
| `POST /api/v1/phones/session` | (the phone, `Authorization: Bearer <credential>`) → `PhoneSession {phoneId, name, user, siteCa, siteCaFingerprint, voice, voiceToken, expiresMs, desk}`; an archived, removed or unknown phone `401`, a browser `403` |
| `GET /api/v1/phones/packs?token=<credential>` | WebSocket: the mix page's ([In-ear packs](#in-ear-packs)) |

- **Pairing:** a code (10 characters, shown `XXXXX-XXXXX`, works once, for 24 hours; shown only in
  the answer that made it) and a QR code of `vesper-herald://pair?server=HOST:PORT&code=CODE`
  (`HOST:PORT` as the caller reached the server; for an app on the server machine itself, that
  machine's address on the network); a browser's is the mix page itself,
  `http://HOST:PORT/mix/#CODE`. The phone sends the code to `…/enrol` and keeps the
  credential it gets (`vph1.<id>.<secret>`; the server keeps hashes only). **The credential opens
  `…/session` and `…/packs` and nothing else.**
- **The session** is what the phone needs for 12 hours at most (`expiresMs`: ask again before): the
  site's certificate to pin, where IDN Voice is (`voice`, the Site Manager's `GET /api/v1/voice`
  answer), a Voice token (`app:voice`, read) and what each program gives it: `desk`
  (`PhoneDesk`). With the desk off or out of reach the session is as good as ever and says so
  (`desk {running: false, mixes: []}`): there is no mix now.
- **Its name in the site** is `phone:<id>`, never a site user: its tokens are issued to that name,
  and archiving, removing, a new code or a passed date withdraw them at once.
- **A date** (`expiresMs`) archives or removes the phone when it passes (`onExpiry`), looked at by
  this server whether anyone watches or not. A lost phone is removed, not archived.
- Changes are in the site's audit (`phone/add`, `phone/code`, `phone/update`, `phone/archive`,
  `phone/reactivate`, `phone/remove`, `phone/pair`, `phone/expired`; never a code or credential)
  and announced with `siteChanged phones`, also when a phone connects or its mixes change. The
  phones are kept with the site's settings.

<a id="in-ear-packs"></a>
### In-ear packs

A musician sets the mix of their own in-ear pack from a tablet's or phone's browser: a normal radio
pack that an aux bus of the desk feeds. The device plays nothing and doesn't talk. The server has
the page at `/mix/` (part of Vesper Site Manager's build; it needs no key and holds nothing).

- **What it may set** is given in Cantor | Live, by operators: which aux buses are packs (the
  desk's command `packs {aux: [3, 5]}`, `CantorStatus.packs`; one taken off the list is taken from
  every device), and which of them a device has (`PATCH /api/v1/cantor/voice/devices/{id}`
  `packs`; a bus that isn't marked `400`). Several devices may have the same pack, and one
  device several.
- **The socket** `GET /api/v1/phones/packs?token=<credential>` takes the device's credential and
  nothing else. It is closed with `4003` when the credential isn't good (any more: archived,
  removed, a new code, a passed date; at once), and with `4004` (`PACK_CLOSE_NO_DESK`) while the
  desk isn't there: ask again. Text messages, JSON:
  - to the device, `PackSays`: `state` (`PackState {name, running, packs, mix, done}`, first and
    at every change, the desk's own too), `meters` (`PackMeters {bus, level, channels}`, peaks in
    dBFS, 10 a second) and `refused {message}` (a change wasn't done; a `state` follows).
    `mix` is the open pack: `PackMix {bus, name, stereo, level, mute, channels: [{n, name, on,
    level, pan?}]}`, levels in dB (−144: off), `pan` only where the pack is stereo and the channel
    isn't a linked pair. The talkback channels aren't listed.
  - from the device, `PackAsk {bus, seq, level?, mute?, channels: [{n, on?, level?, pan?}]}`:
    opens pack `bus` and changes what is given. Levels go up to +10 dB. `done` in the next states
    is the highest `seq` done, so a device can tell its own changes from older news.
- **Every message is checked** against what the device has at that moment. It becomes the desk's
  `send` and `bus` commands for that bus alone; the message has no word for anything else, and
  unknown fields are refused. The desk locked, nothing changes. The bus's limiter and EQ stay as
  the sound desk set them.
- **Which channel is the musician's own** is chosen on the device and kept there; the server
  doesn't know it.

## Site access and pairing

> Types: `crates/protocol/src/site_access.rs` and the [changed types](#changed-types). This section wins over the older text of [Site](#site) where they differ (access levels, the PIN). Beta: no backwards compatibility; what is marked **Removed** is gone, and every PC paired before pairs again once.

A site keeps **one row per PC** (`SitePc`) with the keys its apps hold, its **role** (`PcRole`: `operator` or `admin`) and when it was last seen. Pairing codes carry the role a PC gets. The site's **access setup** (`AccessSetup`) decides what a request may do from its PC's role, an unlock with the site's **admin password**, or a signed-in user. A new site is **not set up** until the setup wizard finishes, and one PC holds the setup meanwhile.

### Callers

| Caller | What it is | What it may call |
|---|---|---|
| **Trusted local** | A request from the server machine: loopback, a local `Host`, not a web page from elsewhere (see [Authentication and pairing](#authentication-and-pairing)); off with `--no-trust-localhost` | Everything, always as `admin`. It may always finish the setup, reset the admin password and uninstall the server through its Launcher |
| **Machine request** | The same request under `--no-trust-localhost` (`MachineRequest`) | Naming a site that was never named (as today), and the admin password reset (`PUT /site/admin-password` without `current`). Nothing else |
| **App key** (Oriel's, Transept's, Cantor's) | A named site key for `app:vesper`, scope `control`, **bound to a PC row**, one per app (`PcApp`: `oriel`, `transept`, `cantor`), named `<App> – <PC>` | Every route, with the PC's [effective role](#effective-role). At the site's server a key of the site for `app:vesper` that isn't bound to a PC row (a key from before PCs, or one made in IDN's own panel) answers `401`: that client pairs again. The site's other servers don't keep the PCs: there a key acts as `admin` (`open`), `operator` (`operatorPcs`) or a viewer (`users`), and site changes are made at the site's server |
| **Launcher key** | A PC's machine key, `app:vesper-launcher`, bound to the PC's machine id | Only `GET /updates/packages` and the package files, `PUT /updates/launchers/{its machineId}`, `POST /updates/launchers/{its machineId}/join-code`, `GET /updates/launchers/{its machineId}/pictures` and `POST /updates/launchers/{its machineId}/app-key/{app}`. It never acts on the site's routes |
| **Signed in with the admin password** | A computer that isn't paired, with the token of a [sign-in](#signing-in-with-the-admin-password) (`vlogin1-…`) | Every route, as `admin`, until it locks. It has no PC row (`SiteSession.pc` absent, `unlocked: true`) |
| **Unpaired** | No valid key | `GET /api/v1/server`, `POST /api/v1/pair`, `GET` and `DELETE /api/v1/pair/{pairingId}`, `POST /api/v1/site/admin-login` and `POST /api/v1/site/admin-login/{loginId}` |

### Effective role

The role a request acts with (`SiteSession.role`). "Admin", "Operator" and "Viewer" are IDN's roles as in [Site](#site): the site's admin actions need `admin`, identify and logs `operator`, reading the audit `viewer`. Reading the site's other state (status, lists, events) needs only a paired PC.

| Access setup | Nobody signed in, not unlocked | Unlocked with the admin password | Signed in as a user |
|---|---|---|---|
| `open` (**default**) | `admin`, whatever the PC's role | (no unlock: `409`) | (no sign-in: `409`) |
| `operatorPcs` | the PC's role | `admin` for this PC's session until it locks | (no sign-in: `409`) |
| `users` | `viewer` (view only), whatever the PC's role | (no unlock: `409`) | the user's own role (the PC's role doesn't apply) |

- In `users` the PC's role doesn't apply: a session acts with its signed-in user's own role (a viewer stays a viewer on an admin PC), and a PC nobody signed in on is view only. Admin elevation by unlocking is `operatorPcs`'s.
- A **session** is one Oriel window or browser tab. `POST /site/unlock` and `POST /site/session` answer its token once (`SiteSession.session`); the client sends it with the PC's key on every request as the header `X-Vesper-Session` (allowed by CORS). Sent with an existing session's token, the unlock or sign-in replaces what that session was. A session ends on lock or sign-out, after 30 minutes idle (an unlock: without an admin action; a sign-in: without a request), when the server restarts, when the access setup changes, or when its PC is removed or pairs again. Sessions are kept in memory, at most 1024 (the longest idle goes first). A request without the header (or with a token of another PC, or an ended one) acts with the PC's role alone.
- The server machine itself is `admin` in every setup.
- `users` on a site that has lost its admin users (a damaged users' file, or removed on another tool): paired PCs are view only, and `GET /site` says `noAdminUser: true`. Add an admin user on the server machine, which is always `admin`.
- After a damaged `site.json`: `users`, every PC view only until an admin sets the access again, and the site counts as set up (the rolling code gives `operator`, never `admin`).

### Signing in with the admin password

Vesper Site Manager's desktop app on another PC of the site's network, or on a VPN that reaches the server, looks after the site with its admin password alone. The PC isn't added to the site and gets no key.

1. `POST /site/admin-login` → `AdminLoginOffer`: the server's half of a SPAKE2 exchange, and how the password is hashed (Argon2id: salt and costs).
2. The client hashes the password typed the same way, finishes the exchange, and sends its half and a proof that it has the same key: `POST /site/admin-login/{loginId}` with `AdminLoginProof` → `AdminLoginDone`. The server's proof in it shows that the client reached a server that knows the password's hash; a client that gets another one stops there.
3. Both sides derive the session's token from the key (`vlogin1-` and 64 hex digits): the client sends it as `Authorization: Bearer`. Crate `vesper-login` has both sides.

- **What it protects:** the password is never sent, and what is sent can't be used to try passwords. The requests afterwards are plain HTTP like a paired PC's, token included: someone who can listen on the network can read them and use the session until it ends.
- **Tries:** an offer takes one answer, within a minute. 5 wrong in a row lock out that address (1 minute, doubling to 15), and 20 wrong from all addresses together lock out every sign-in of this kind; at most 10 sign-ins are started a minute per address.
- **Where:** the site's server only, once the site is set up and has an admin password, and not in `users` (people sign in as themselves). Only from private, link-local, carrier-grade NAT (`100.64.0.0/10`) or loopback addresses, and not through a Launcher's link, a proxy or a tunnel (`X-Forwarded-For` and the like): from the internet a PC joins the site first.
- **It ends** on `DELETE /site/unlock`, 30 minutes after its last change (reading doesn't count), with a new admin password, a change of the access setup, or a restart of the server. Its key then answers `401`.
- Every answer, right or wrong, is in the audit as `admin_login`, with the computer's name and address.

### Routes

All paths are under `/api/v1`. Errors are the usual `ErrorResponse`. Every change is audited (Vesper's audit, `source: "vesper"`, with the PC's name as the client), refusals too.

**Pairing (the client's side)**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `POST /pair` | `PairRequest {code?, clientName, browser?, launcher?, appKeys?}` → `200 PairResponse` (paired), `202 PairPending` (waits for an admin) | unpaired | `401` wrong or used code (at the site's server), `429` 5 tries a minute per address / 3 waiting per address / 64 waiting, `400` bad `launcher`, `409` a Launcher at a relay, `503` no site |
| `GET /pair/{pairingId}` | → `200 PairResponse`, `202 PairPending` | unpaired (the id is secret) | `403` denied (says why), `404` ended or fetched |
| `DELETE /pair/{pairingId}` | → `204` | unpaired | `404` |

- `code` is the rolling code or a minted one. The role that code gives becomes the PC's role (`PairResponse.role`).
- `launcher: <machineId>`: a Vesper Launcher pairs its PC. The PC row's id is the machine id. Paired, the answer holds the **Launcher key** (`token`, `clientId`) and, unless `appKeys: false` (a display box sends it), the PC's **app keys**, one per app (`PairResponse.appKeys: PairedAppKey[]`, `{app, key: {token, keyId}}`; today Oriel's, Transept's and Cantor's, each at the PC's role). The Launcher keeps them in its own state (`site.json`, readable by the Launcher's account only) and hands each over to its app on the PC once the app is installed (`GET /launcher/v1/app-key/{app}` → `AppKeyHandoff`). That hand-over is local to the PC (the Launcher's API). A Launcher that holds no key for an app yet (the app is newer than the PC's join) has one made when the app first asks. A machine id that already has a row pairs again: its keys from before are revoked, and its row keeps its id and takes the new name and the new code's (or approval's) role. The answer also carries `linkToken` (at the site's server, while its link runs): an IDN enrolment token (`IDNJ1-…`, single use, one hour) with which the PC joins the site as a machine over the link, tagged `vesper-pc=<pc id>` (`LINK_PC_TAG`) so it may open the Vesper API there; see [Remote access](#remote-access).
- Without `launcher`: Oriel (or a browser) pairs by itself. The row gets a new id (`pc-` and 16 hex digits) with the Oriel key only. The key lives 10 years, or a year with `browser: true`.
- At a relay (another server of the site) only the relay's own code is checked, by the site's Site Manager. A minted code is checked only at the site's server, so at a relay it counts as wrong: the pairing waits for an admin (`codeWrong`). The relay's code gives the rolling code's role. The PC row is made at the site's server when the relayed key is approved (`SitePc.via`: the relay's name).

**Pairing codes**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /site/pairing-code` | → `SitePairingCode {code, role, kind: "rolling", expiresInSeconds}` (at a relay `role` reads `operator`: the site's server decides, `admin` while it isn't set up) | `admin` or trusted local | `503` at a relay before the site gave it one |
| `GET /site/pairing-codes` | → `SitePairingCode[]`: the minted codes still waiting (with `id`, `madeBy`) | `admin` | |
| `POST /site/pairing-codes` | `MintPairingCode {role}` → `201 SitePairingCode {kind: "minted", id}` | `admin` | `409` 8 waiting already, `503` not the site's server |
| `DELETE /site/pairing-codes/{id}` | → `204`: taken back | `admin` | `404` |

The rolling code is readable remotely now. `siteChanged pairingCodes` is sent each time it rotates and each time a minted code is made, used, taken back or expires, so the screens showing it refetch.

**Approvals**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /site/pairings` | → `PairingRequest[]`, with `appKeys` for a Launcher that asks for the PC's app keys too | paired | |
| `POST /site/pairings/{id}/approve` | `ApprovePairing {role?}` (absent: `admin` while the site isn't set up, else `operator`) → `204` | `admin` | `404` no longer waiting, `400` bad role |
| `POST /site/pairings/{id}/deny` | `DenyPairing {reason?}` → `204` | `admin` | `404` |

**PCs**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /site/pcs` | → `SitePc[]`, by name: each with its Launcher key and `apps: SitePcApp[]` (`{app, key, state: notInstalled \| inUse}`; empty for a display box) | paired | |
| `PUT /site/pcs/{id}` | `PutPc {name?, role?}` → `SitePc` (1–40 characters). A new name renames the PC's keys too, as pairing names them (`Vesper Launcher – <name>`, `Oriel – <name>`, `Transept – <name>`, …; IDN's `api_key_rename`: the keys go on working). A key that can't be renamed keeps its old name and never holds up the rename: the answer's `keysNotRenamed` (`"<key id>: <why>"`) and the audit (`pc/update`, `keysNotRenamed`) say which | `admin` | `400` name, `404` |
| `DELETE /site/pcs/{id}` | → `204`: **Remove** revokes every key of the row (the Launcher's and every app's), ends its sessions, and releases the setup if it held it (its Launcher's queued actions stay listed, but its key no longer fetches them) | `admin` | `404`; `503` when a key couldn't be revoked (the row is gone anyway) |
| `DELETE /site/pcs/me` | → `204`: the calling PC's own row goes (Oriel that received the PC's key from its Launcher drops the Oriel-only row it paired by itself before) | Oriel key of a row **without** a Launcher key | `409` the row has a Launcher key |
| `POST /updates/launchers/{machineId}/app-key/{app}` | `{}` → `201 PairedKey`: the PC's key for `app` (`oriel`, `transept`), made or **re-issued** (the one before is revoked; the other apps' keys stay). The PC's role stays | that machine's Launcher key only | `404` another app, `403` any other key, `503` the Site Manager isn't running |
| `GET /updates/launchers/{machineId}/pictures` | → `CameraPictures {pictures: [{id, name, source}]}`: the pictures this server sends on the network now that the PC can show as a webcam (Vesper Camera, in the Vesper Launcher): each screen's running IDN output that isn't a key or for a group of receivers only, by the screen's name (with the output's where the screen has several), then Transept's program and vertical version. `id` stays the same after a rename; `source` is the IDN source, `HOST (name)` | that machine's Launcher key only | `403` any other key |

- `GET /site/api-keys` still lists every key of the site. `SiteApiKey.pc` names the row a key belongs to. Revoking a PC's key there takes it off its row, and a row left with no key goes.
- The unused-key sweep (24 hours) is unchanged for keys handed to a client, with one exception: an app key held by a Launcher (`SitePcApp.state: notInstalled`) is never swept while its row's Launcher key lives.

**Access, unlock and sign-in**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /site/settings` | → `SiteSettings {enabled, joinMode, access: AccessSetup, adminPasswordSet, revision}` | `admin` | |
| `PUT /site/settings` | `SiteSettings` with `If-Match` → `SiteSettings` | `admin` (while not set up: only the setup's holder) | `409` stale revision, `409` `operatorPcs` without an admin password set, `409` `users` without an admin user, `409` the setup is held by another PC |
| `PUT /site/admin-password` | `SetAdminPassword {current?, password}` → `204` | `admin` giving `current` when one is set; trusted local or machine request without `current` (the **reset**) | `400` shorter than 8 characters, `401` wrong `current` (counts as a wrong try), `429` locked out |
| `POST /site/unlock` | `AdminUnlock {password}` → `SiteSession` | Oriel key, `operatorPcs` | `401` wrong password, `429` locked out (5 wrong in a row: 1 minute, doubling to 15), `409` another setup or no password set, `400` from the server machine |
| `DELETE /site/unlock` | → `204`: lock | Oriel key, signed in with the admin password | |
| `POST /site/admin-login` | → `AdminLoginOffer` | anyone near ([above](#signing-in-with-the-admin-password)) | `403` from the internet, `409` no admin password, not set up, `users`, or not the site's server, `429` locked out or too many |
| `POST /site/admin-login/{loginId}` | `AdminLoginProof {message, proof, clientName}` → `AdminLoginDone {proof}` | anyone near | `401` wrong, `404` answered or too late, and as above |
| `GET /site/session` | → `SiteSession` | paired, trusted local | |
| `POST /site/session` | `SiteSignIn {user, password}` → `SiteSession` | Oriel key, `users` | `401`, `429` 5 a minute per address, `409` another setup |
| `DELETE /site/session` | → `204`: sign out, and lock | Oriel key | |

- The admin password is chosen by an admin, at least 8 characters, stored only as an Argon2id hash in `site.json` (as the PIN was), never shown or sent back. It stays when the setup changes. A new password locks every other PC unlocked with the old one.
- Each unlock is audited (`unlock`, right, wrong or locked out) with the PC's name and address. So are each lock (`lock`), each password change (`admin_password/set`) and each reset (`admin_password/reset`).
- The reset is only possible on the server itself: Vesper Site Manager on that PC (the desktop app through the PC's Launcher, a browser there directly), or `vesper-launcher admin-password reset` on a server without a desktop. The Launcher asks the running server over loopback. Without `current` the request is the reset whenever it comes from the server machine: trusted, or under `--no-trust-localhost` a keyless request from loopback addressed to a local host name and not from a web page elsewhere (as for naming a new site).
- Users and their roles: `GET /site/users`, `PUT/DELETE /site/users/{name}`, `PUT /site/password` (the IDN site password: the built-in administrator's, separate from the admin password), as in [Site](#site).

**Setup**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /site` | `SiteStatus.setup: SiteSetupState {setUp, holder?: {pcId?, name}, youHold}` | paired | |
| `POST /site/setup` | `FinishSetup {access, adminPassword?}` → `SiteStatus`: sets the access setup and the admin password (needed for `operatorPcs` unless set), and marks the site set up, in one go | the setup's holder (effective role `admin`) or trusted local | `409` already set up, `409` held by another PC (the message names it), `400` password, `409` `users` without an admin user |
| `POST /site/setup/take-over` | `{}` → `SiteStatus`: this PC holds the setup now (when its holder went away) | `admin`, or trusted local | `409` set up already |

The wizard's first step (Library) uses the library and Codex routes ([Codex](#codex)); its second step (Access setup + admin password) is `POST /site/setup`.

**The server machine's Launcher (for Vesper Site Manager)**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /server-machine` | → `ServerMachineStatus {reachable, problem?, launcher?: LauncherReport}`: the products and services on the site server's own machine and their state | `admin` | |
| `GET /server-machine/log?maxBytes=` | → `LogTail`: the end of the Launcher's own log (256 KiB by default, at most 4 MiB) | `admin` | `400` bad `maxBytes`, `503` the Launcher doesn't answer (or is too old to give it) |
| `POST /server-machine/actions` | `ServerMachineAction` (`{"type":"restart","product"}`, `install {product, version}`, `update {product, version}`, `uninstall {product}`) → `202 ServerMachineStatus` | `admin`. **Uninstalling `vesper`** (the server itself): trusted local only | `403` uninstalling the server remotely, `404` unknown product, `409` not installed / installed already / not a service, `503` the machine's Launcher doesn't answer |

The server passes these on to its machine's Launcher over loopback (`127.0.0.1:5556`, the Launcher's local API; `ServerConfig::launcher_api`), and audits each one (`server_machine/<type>`), refusals too. What it asks the Launcher (the Launcher's side; its requests carry `Content-Type: application/json`):

| `ServerMachineAction` | Launcher request | Notes |
|---|---|---|
| (status) | `GET /launcher/v1/status` → `LauncherReport` | `reachable: false` with `problem` when it doesn't answer |
| (log) | `GET /launcher/v1/log?maxBytes=` → `LogTail` | its `--log-file` (`source: file`), else on Linux the journal of `vesper-launcher.service` (`journal`), else `none` with a `note` |
| `restart` | `POST /launcher/v1/products/{product}/stop` `{}`, then `…/start` `{}` | `409` for a product the Launcher doesn't run (`state: installed`) or that isn't installed |
| `install`, `update` | `POST /launcher/v1/actions` with `LauncherAction` `install` / `update` `{product, version}` → `UpdateOutcome` | `409` installing what is installed, updating what isn't |
| `uninstall` | `POST /launcher/v1/products/{product}/uninstall` `{}` → `202 {}` | Uninstalls the product and stops managing it (a role chosen in the Launcher is unticked for it), after the answer: the next status shows it. `404` unknown, `409` not installed or not one the Launcher uninstalls (only `vesper`, `vesper-oriel`, `vesper-mosaic-display`). The Launcher takes `vesper` only from a request it sees come from its own machine (a loopback peer) that no proxy passed on (`Forwarded`, `X-Forwarded-For`, `X-Real-IP`): `403` otherwise |

The checks run on the Launcher's status first; the action itself runs after the `202` (installs take minutes), and the next status shows how it went.

**The server's machine (for Vesper Site Manager)**

| Route | Body → answer | Who | Errors |
|---|---|---|---|
| `GET /outputs/status` | → `OutputReport[] {binding, name, screen, screenName, screenEnabled, transport, enabled, live}`: every output binding in configuration order (switched off too), then the command-line outputs of each running screen. `transport`: `idn` (IDN Open Protocol, compatible with NDI®), `omt`, `display` (full screen), `window` (a display output in a window), `sdi`, `png`, `preview`, `placeholder` (a slot without hardware), `unknown`. `live` (the show state's `OutputState`: `status` `ok` / `unavailable` / `error` with `detail`, the delivered `width`, `height`, `frameRate`, `delayFrames`, `framesSent`, `framesDropped`, `errors`): `null` while it doesn't run | any client (as `GET /server/details`) | |
| `GET /server/machine` | → `MachineDetails {gpu, network, volumes}`. `gpu: GpuDetails {name, backend, deviceType, driver, software, vramTotal, vramUsed, videoDecoder, softwareDecode}`: the renderer's adapter as it started (no second GPU device is made to read it; `null`s until the renderer runs), video memory where the system says (Linux: AMD GPUs' `mem_info_vram_*`), the GPU video decoder (`VA-API` on Linux; `null`: software). `network: {interfaces: NetInterface[] {name, up, loopback, ipv4, ipv6, mdns}, mdns, ports: ListenPort[] {port, what, address}}`: interfaces by name (loopback last), `mdns` on each interface the announcement goes out on (up, not loopback, not point-to-point); `what` is `api`, `siteDiscovery`, `siteManager`, `remoteCompat`, `launcher`. `volumes: VolumeInfo[] {mount?, filesystem?, total, available, folders: [{what, path}]}`: one per volume holding the data folder (`data`), the Codex's folder (`codex`), its media library (`mediaLibrary`) and the data folder's `media` (`mount` and `filesystem` from `/proc/self/mountinfo` on Linux, the drive or share on Windows) | `admin` | |
| `GET /server/log?maxBytes=` | → `LogTail {text, truncated, size, source: "memory"}`: the end of the server's own log since it started (the last 4 MiB are kept in memory, whatever the log goes to), from a line's start, without terminal colours; 256 KiB by default, at most 4 MiB | `admin` | `400` bad `maxBytes` |
| `GET /server/log/download` | → the whole kept log, `text/plain` with `Content-Disposition: attachment; filename="vesper-<date>.log"` | `admin` | |

Refusals are audited (`server/machine`, `server/log`, `server_machine/log`). Live changes come over the WebSocket; a panel without the show state connects with `?stream=events` (see [WebSocket](#websocket)).

### State machines

**The rolling code** (one per server; a relay shows the site's code for it instead)

```text
current(code, made, wrong=0) ──right code used──► new code
                             ──10 minutes──────► new code
                             ──10 wrong codes (any addresses)──► new code
role = admin while the site isn't set up, operator once it is (read at use)
```

**A minted code**

```text
waiting(role, 10 minutes) ──used once──► used     (siteChanged pairingCodes)
                          ──10 minutes──► expired
                          ──DELETE──────► taken back
```

Wrong codes count against the rolling code only. A minted code isn't burnt by them: at most 8 wait at once, each for 10 minutes, and the per-address limit stays.

**A pairing** (as today, plus the role): `waiting` → `approved(role)` | `denied` | `withdrawn` | `ended` (10 minutes, or a minute after its client last asked). An approved answer not fetched before the pairing ends is revoked, and so is its row.

**A PC row**

```text
(none) ──paired with a code / approved──► row(role; Launcher key and app keys | Launcher key | Oriel key)
row ──PUT /site/pcs/{id}──► renamed / new role
row ──…/app-key/{app} (Launcher key)──► that app's key made or re-issued (the one before revoked)
row ──same machine id pairs again──► keys replaced, new role
row ──DELETE /site/pcs/{id}, or its last key revoked or swept──► (none): every key revoked, unlock and sign-in ended, setup released
```

**A key**: issued → in use (first use) → revoked (Remove, re-issue, the machine pairing again, Vesper Site Manager ▸ Security, the unused sweep). An app key of a Launcher's row is `notInstalled` until its app first uses it.

**An unlock** (`operatorPcs`, per PC): `locked` → `unlocked` (right password) → `locked` on `DELETE /site/unlock` or `/site/session`, 30 minutes without an admin action, a restart, a new admin password (other PCs), a change of the access setup, or the PC removed.

**A sign-in** (`users`, per PC, kept across restarts): `signed out` → `signed in(user)` → `signed out` on `DELETE /site/session`, the user's new password (other PCs), the user removed, the access setup changed, or the PC removed.

**Set-up flag**

```text
not set up, no holder ──first PC paired (code or approval)──► not set up, held by that PC
not set up, held      ──POST /site/setup (holder or trusted local)──► set up (for good)
                      ──POST /site/setup/take-over──► held by the caller
                      ──holder removed──► not set up, no holder
```

### Changed types

| Type | Change |
|---|---|
| `PairRequest` | `+ oriel?: bool`: with `launcher`, make the PC's Oriel key too (absent: yes; a display box sends `false`) |
| `PairResponse` | `+ pcId?`, `+ role?: PcRole` (both absent through a relay: the row is made at the site's server), `+ oriel?: PairedKey` (with a Launcher's pairing). `clientId` stays the key's id |
| `PairingRequest` | `+ oriel: bool` (a Launcher asking for the Oriel key too) |
| `ServerInfo` | **Removed:** `pairingCode`, `upgradeCredential` |
| `SiteStatus` | `+ setup: SiteSetupState` |
| `SiteSettings` | `access: AccessSetup`; `+ adminPasswordSet`; **Removed:** `pin`, `pinSet` |
| `SiteSession` | `access: AccessSetup`; `role` is the effective role; `+ pc?: SessionPc`; `+ userRole?` (the signed-in user's own role); `unlocked` means the session's admin password unlock; `+ session?` (the session's token, only in the answer to an unlock or a sign-in) |
| `SiteApiKey` | `+ pc?: string` (the row it belongs to) |
| `SitePart` | `+ pcs`, `+ pairingCodes` |
| `SiteAccess` | **Removed** (now `AccessSetup`) |
| `SiteUnlock {pin}` | **Removed** (now `AdminUnlock {password}`) |
| `PairingCode` | **Removed** (now `SitePairingCode`) |
| `UpgradeCredential`, `ClientInfo` | **Removed** |

### App keys per app (0.5.6)

The PC's Oriel key became one key per app (`PcApp`: `oriel`, `transept`; another app is added to the enum). No compatibility with the names before:

| Before | Now |
|---|---|
| `PairRequest.oriel?` | `appKeys?` |
| `PairResponse.oriel?: PairedKey` | `appKeys?: PairedAppKey[]` (`{app, key}`) |
| `PairingRequest.oriel` | `appKeys` |
| `SitePc.oriel?`, `orielState: none \| notInstalled \| inUse` (`OrielKeyState`) | `apps: SitePcApp[]` (`{app, key: PcKey, state: AppKeyState}`; `notInstalled \| inUse`) |
| `OrielKeyHandoff` | `AppKeyHandoff` (`+ app`) |
| `LauncherSiteInfo.orielKey?` | `appKeys: LauncherAppKey[]` (`{app, keyId}`) |
| `POST /api/v1/updates/launchers/{machineId}/oriel-key` | `POST …/app-key/{app}` |
| Launcher: `GET /launcher/v1/oriel-key`, `POST …/oriel-key/reissue` | `GET /launcher/v1/app-key/{app}`, `POST …/app-key/{app}/reissue` |
| `site.json` (server) PC row `orielKey` | `appKeys: {app: keyId}` |
| `site.json` (Launcher) `oriel` | `appKeys: {app: {token, keyId}}` |

Upgrading: the server forgets the PC rows' Oriel keys (they no longer count at the site's server). A PC with a Launcher gets new keys by itself: Oriel's refused key makes it ask its Launcher again, which holds none now and has one made with its Launcher key. A PC paired by Oriel alone (no Launcher) loses its row and pairs again once.

### Removed

- **Credentials from before site keys:** `POST /api/v1/pair/upgrade`, `ServerInfo.upgradeCredential`, `GET /api/v1/clients`, `DELETE /api/v1/clients/{id}`, `<data>/machine/clients.json`.
- **`GET /api/v1/pairing/code`** (local only) and `ServerInfo.pairingCode`: use `GET /api/v1/site/pairing-code`.
- **The admin PIN** and the access levels `open` / `pin` / `users`: `SiteSettings.pin` and `pinSet`, `POST /site/unlock {pin}`, `site.json` `pinHash`. Its lockout rules carry over to the admin password.
- **Oriel keys without a PC row**: every client pairs again once. Sign-ins kept per client across restarts are gone too: a sign-in is a session now.
- **`POST /api/v1/updates/launchers/{machineId}/idn-join`**, the join code's path before 0.2.0: `join-code` only.
- `site.json` `pairingKeys` and `launcherKeys`: replaced by the PC rows (`pcs`: id → name, role, Launcher key id, Oriel key id, browser, via, paired at), the setup (`setUp`, `setupHolder`) and the admin password (`adminPasswordHash`). Sign-ins are kept per PC id.

## Codex

**Vesper Codex** is the content store, a module of every Vesper server: each server keeps its own Codex, so a site has several (the site server's, and those of the boxes set to show their own; see [Several Codexes](#several-codexes)); other buildings reach them over the church VPN. Content lives in **collections** (per campus, ministry or room), each holding presentations, libraries (the sidebar shelves, unchanged: `Library`, `/api/v1/libraries`), playlists, themes, media assets, media bins and roots, global groups, and the timers, messages, props, macros, clear groups and stage layouts that slide actions refer to. Screens, looks, show settings, masks and inputs stay with each box. A box shows one **active collection**; the content routes above act on it, unchanged.

Every server with this module announces the capability `codex` in `GET /api/v1/server`, whatever its part in the site's Codex: the box that holds it and a show box alike (its part is `GET /api/v1/codex`'s `role`). Every route below exists on both; where a show box answers differently, the text says so.

### Roles and status

`GET /api/v1/codex` (`CodexStatus`) is this box's view of the site's Codex:

- `id`: the Codex's ID; `role`: this box's part in it: `host` (it holds the Codex, `codex/` in its data folder; a server on its own is the host of its own Codex), `client` (a **show box**: it shows a copy of one of the site's collections, see [Show boxes](#show-boxes)) or `dormant` (a show box whose first copy is on its way: its own Codex is asleep, kept intact on disk, read only, still shown);
- its active `collection` and `collectionName`; counts: `collections`, `documents`, `trash`, `deletedCollections`;
- `mediaLibrary` (`MediaLibraryStatus {available, problem?, served}`, see [Media](#codex-media));
- `keep` (`all`, the default, or `upcoming`): [which playlists' media](#kept-playlists) the box keeps as a show box;
- on a show box also `sync` (`CodexSync`, see [Show boxes](#show-boxes)) and `dormantCollection` (its own Codex's active collection, shown again when it leaves the site).
- on the box that hosts the Codex, `boxes` (`CodexBoxSync[]`, omitted when empty): the show boxes that followed one of its collections in the last 24 hours, learnt from their requests over the [box-to-Codex link](#box-to-codex-link): `fingerprint`, `name` (its name in the site), `collection`, `seq` (the change-log position it has been sent; `null` until it asked for changes), `behind` (entries behind the collection's newest; `null` while unknown), `lastSeen` and `online` (it asked in the last 10 minutes; a box asks every 30 s and at once after the Codex's push). A box that starts following, switches collection, comes back or moves on in the change log sends `codexChanged {parts: ["status", "collections"]}`.

`codexChanged {parts: ["status"]}` says when to read it again.

### Collections

- **Collections** (`CollectionSummary`: the `Collection` document `{id, name, description?, color?, sortKey, purpose, createdAt}`, its `revision`, `active` (this box shows it), `readOnly` (written by a newer server version), `counts` per kind, `documentBytes` on disk and `mediaBytes` of the media files its assets use, each once, and on the Codex box `boxes {showing, synced}`: the Vespers showing it (the online show boxes following it, plus the Codex box itself when it is its active collection) and how many of them have every change, for "Synced to 2 of 3 Vespers"; `{0, 0}` on a show box). Listed by sort key, then name. Create with a name (and optionally `description`, `color`, `purpose`, `sortKey`; a new one goes last); change with `If-Match` (omitted fields stay, `null` clears `description` and `color`); delete with `If-Match` (any collection but the one this box shows: `409`, assign another one first). Names are 1–200 characters; validation errors are `400` with `field`; a stale `If-Match` is `409` with `current` (the summary now).
- **Collection trash** (`GET /api/v1/codex/collection-trash`, `DeletedCollection[]`, newest first: the `collection`, its `revision`, `counts`, `documentBytes`, `mediaBytes`, `trashItems`, `deletedAt`, `by`): a deleted collection disappears from the list, from the status counts and from every other view, but stays on disk intact (its documents, change log and media references) **with no expiry**, until an admin restores it (`POST /api/v1/codex/collection-trash/{id}/restore` → `CollectionSummary`, back as it was; `409` for one whose `collection.json` can't be read, which then stays in the collection trash) or deletes it for good (`DELETE /api/v1/codex/collection-trash/{id}`, `If-Match` optional → `204`: its documents, its change log and its entries in the item trash go). While a collection is in the collection trash, its item trash entries are left out of `GET /codex/trash` (they still expire after 30 days) and can't be restored (`409`); they come back with it.
- **Assignment** (`PUT /api/v1/codex/assignment {collection, confirm?}`): the collection this box shows. The box switches at once and keeps running (like after `reloadData`: a live slide from the other collection is cleared, the screens stay), records it in `machine/codex.json` (kept across restarts), and announces every document that came or went with `documentChanged` (`removed` ones name the collection they left). While something is live on the box (a slide or announcement, background or foreground media, audio, a prop, a message), the switch is refused with `409 liveShow`, whose message names what is live (and `error.live` lists it, each item named for people, e.g. `a slide of “…”`, `the message “…”`), unless the request carries `"confirm": true`. On a show box the named collection of the site's Codex is copied first (see [Show boxes](#show-boxes)).
- **Access.** Reading needs a paired client, like every route. Content edits stay as they are (every paired client, at every access level). Creating, changing and deleting collections, restoring a deleted collection, deleting it for good and the assignment are the site's admin actions (see [Site](#site)): at `open` any paired PC, at `operatorPcs` an admin PC or an unlocked session, at `users` a session signed in as an admin (or on an admin PC); otherwise `403`. They are in the site's audit (`codex.createCollection`, `codex.updateCollection`, `codex.deleteCollection`, `codex.restoreCollection`, `codex.purgeCollection`, `codex.assign`), refused ones too.
- **Writes are serialized:** every collection write (content edits included) goes through one writer, in order; `reloadData` waits for it.

### Change log and trash

- **Change log** (`GET /api/v1/codex/collections/{id}/changes?since=<seq>&limit=`, `CollectionChanges {from, to, changes, resync}`): every document added, changed or removed in the collection, oldest first, once it is on disk, as `ChangeEntry {seq, at, kind, id, change, revision?, by: {client, clientId?, machine}}` (`by.client`: the paired client's key name, `server machine`, `reload` for what `reloadData` found changed on disk, or `migration` for old-layout documents moved in and media locations rewritten at a start; `machine`: the server ID the write came in through, a show box's for its forwarded edits). `seq` grows by one per entry and is never reused. Ask with the last `to` you got (`since=0` the first time); at most `limit` (default and most 1000) entries come at once, and `to` is then the last one sent. The log is compacted when it passes 10,000 entries or its oldest is 90 days old (entries older than 90 days go, at most the newest 5,000 stay): asking from before what it still holds, or from beyond its newest `seq` (another Codex's numbers), answers `resync: true` with no changes; refetch everything and continue from `to`. A change that is on disk but whose entry couldn't be appended (a full disk, a stop in between) is appended at the next change or the next start.
- **Trash** (`GET /api/v1/codex/trash`, `TrashItem[]`, newest first: `{id, collection, kind, docId, name, deletedAt, expiresAt, by, subtree, moved?}`): every deleted presentation, library, playlist or folder, timer, message, prop and stage layout goes there for 30 days (a folder in one entry with its sub-folders and playlists, `subtree` counting them). `POST /api/v1/codex/trash/{id}/restore` (body optional: `RestoreTrash {putBack?}`) recreates them in their collection with their IDs and content (a content edit: any paired client; `TrashRestored {collection, kind, documents, putBack?}`; with `putBack: true`, what the delete moved out of the folder or bin (`moved`, below) goes back in the same change, of it only what is still where the delete put it: a playlist or folder still in the folder it was moved to goes back into the restored folder at its place, items still in the bin they were moved into leave it (the restored bin holds them again); `putBack` answers how many went back, `moved` in the list says how many it names; `409` when it can't, e.g. the presentation's library is gone too: restore that first, or its collection was deleted); sending a deleted document back to its create route (undo) takes it out of the trash too. `DELETE /api/v1/codex/trash` empties it for good (admins, audited as `codex.purgeTrash`; `TrashPurged {purged}`). Expired entries are removed hourly. A damaged trash index (a crash in the middle of a delete) is rebuilt from the entries' own files: no entry is lost with it.

<a id="codex-media"></a>
### Media

- **The media library.** The Codex's media files are hosted by IDN: the Codex box runs IDN's site media library in `codex/library/` (named `Codex`; a folder per collection, by its name), served to the site's machines with the Codex's own membership once it has one (`mediaLibrary.served`). Media assets refer to its items as `{"type": "library", "id", "sha256"}`: the item's lasting ID (it survives renames and moves in the library) and the SHA-256 of its file. A library IDN can't open (its index can't be read) is reported in `mediaLibrary` (`available: false`, `problem`), nothing in it is changed or recreated, its media are missing and uploads can't finish (`503 unavailable`) until it opens again (at the next start or `reloadData`). The Codex marks every item a document uses (a collection's media asset, a deleted collection's, a document in the item trash) as in use in the library (holder `vesper-codex`), at start and after every write that changes media references; the library refuses to delete a marked item unless a person types its name back. Items no document uses stay in the library unmarked: the Codex never deletes library items itself (removing media is the library owner's action, through IDN's delete and trash). Older documents' `{"type": "managed", sha256, extension}` locations (the Codex's own store before, `codex/media/`) still read; at start the Codex box moves that store into the library (resumably; files whose ending the library doesn't take stay where they are, and move in at a later start once it takes them) and rewrites those locations as `library` ones (schema 3, see [Screen configuration](#screen-configuration)). The library takes IDN's media endings and every ending Vesper plays.
- **Media uploads** (a content edit: any paired client) are resumable and deduplicated by SHA-256. `POST /api/v1/codex/uploads` with `CreateUpload {collection, name, size, sha256?, bin?, relativePath?, replaces?}` → `201 UploadInfo {id, collection, name, size, offset, sha256?, bin?, createdAt, updatedAt, expiresAt}`; the extension of `name` must be an image, video, audio or font type the media library takes (`400` with `field` otherwise, and for a size over the server's limit, 64 GiB by default, or a bin that isn't a manual bin of the collection). Then `PUT /api/v1/codex/uploads/{id}` sends the bytes in chunks of any size, each with `Content-Range: bytes <start>-<end>/<size>` (no body limit on this route): a chunk must start at `offset` (`409` with `UploadConflict {error, offset}` otherwise: continue from there); a chunk that breaks off keeps the bytes that came (`GET /api/v1/codex/uploads/{id}` says the offset); one longer than its range is dropped (`400`). `POST /api/v1/codex/uploads/{id}/finish` (optional `FinishUpload {sha256}`, needed when the upload didn't carry it) checks the size (`409 {offset}` while bytes are missing) and the SHA-256 (`400` with `field: sha256` on a mismatch: the upload is dropped, send the file again), takes the file into the media library under its uploaded name (made a file name every platform takes: `: ? * " < > |` become `_`, no trailing dot or space, `_` before a device name such as `CON`), in the collection's folder (or drops the bytes when the library has that file already), and answers `201 UploadFinished {collection, asset, revision, deduplicated, binItem?, existing?}`: a new `MediaAsset` with a `library` location (and a new last item of the bin, when one was named), announced with `documentChanged`; the item is marked in use. When the collection has an asset for those bytes already (the same SHA-256; not a theme's asset), no second asset is made: `asset` is that one and `existing: true` (it is pointed at the library item when its file was elsewhere, and added to the named bin unless it is in it already: `binItem` is its item there). Another collection gets an asset of its own for the same file. An upload with `replaces` relinks as below. A font file (`.ttf`, `.otf`, …; not with `replaces`) goes into the library's `Fonts` folder whichever collection it was sent with: no media asset is made, and the finish answers `UploadFinished {collection, revision: "", deduplicated, font: LibraryFont}` without `asset` (see `GET /codex/fonts`). Without an open media library the finish answers `503 unavailable` and the upload stays (finish it again later). The server then probes the file (size, duration, frame rate, codec, audio, alpha; the library's own background probe shares that probe) and makes its thumbnail at low priority; the asset's `probe` is filled with another `documentChanged` (a file that can't be read is marked `unsupported`). `DELETE /api/v1/codex/uploads/{id}` cancels; `GET /api/v1/codex/uploads` lists the open ones. An upload with no new chunk for 24 hours is dropped. Limits: a new upload must leave 5 % of the disk plus 2 GiB free after every open upload is complete, and each chunk the same (`507 insufficientStorage`); at most 64 open uploads and 4 chunks received at once (`429 rateLimited`).
- **Media files by SHA-256** (`GET /api/v1/codex/blobs/{sha256}.{ext}`): the library's item with that SHA-256 (else a file of the old managed store), with `Range` requests, `ETag: "<sha256>"` (`If-None-Match` → `304`) and a long cache lifetime (the content never changes). `GET /api/v1/codex/blobs/{sha256}.{ext}/thumbnail`: a 320 px wide JPEG (an image, or a video's frame at 10 %; a generic picture for audio), made on first request when the probe hasn't made it yet; `ETag`, `304`. A video whose frame can't be decoded (yet) gets the generic picture without an `ETag` and with `Cache-Control: private, max-age=60`, so a thumbnail made later is fetched.
- **Missing media** (content edits: any paired client). `GET /api/v1/codex/collections/{id}/media?status=online|missing|unsupported|all` (comma-separated; default `all`; sorted by name) lists `CollectionMedia {asset, revision, availability, problem?, library?, createdAt?, modifiedAt?, lastUsedAt?}` (the list times, for sorting: `createdAt` / `modifiedAt` the asset's own, `MediaAsset.createdAt` / `modifiedAt` stamped when the Codex writes it, else its file's as for presentations; `lastUsedAt` when this server last showed it live): `availability` (`online`, `missing`, `cloud`: only in the cloud, or `copying`: on its way to this server, `percent` how far) is worked out on request (the file of the asset's location found on this box: the library's item is there now, a managed file of the old store, a path under a media root bound here); the asset's stored `status` is the last known one and is written only when it actually changes. Library items a collection uses that change or vanish in the library (moved, rewritten, deleted there) are announced as they happen with `codexChanged {parts: ["media"], collection}`: refetch that collection's media. Every relink appends a `RelinkRecord {method, previous, at}` to the asset's `relinks`, sets its `status`, is announced with `documentChanged` (and probed again):
  - **manual**: `POST /api/v1/codex/collections/{id}/media/{asset}/relink` with `RelinkTarget` `{"type": "library", id}` (an item of the media library; `400` with `field: id` otherwise, `409` while the library is still reading its SHA-256), `{"type": "blob", sha256, extension}` (a media file the Codex has by its SHA-256: the library's item with those bytes, else a managed file of the old store; `400` with `field: sha256` otherwise) or `{"type": "linked", root, path}` (a root bound here or among the collection's media roots, a relative path that stays below it; `400` with `field` otherwise) → `RelinkedAsset {asset, revision}`; or an upload with `CreateUpload.replaces: <asset>`, whose `finish` relinks that asset to the uploaded file (`UploadFinished.relinked: true`) instead of making a new one;
  - **search**: `POST …/media/search` (`RelinkSearch {assets?, dryRun?}`; default: every missing asset) tries, in order, for library and managed media the library's item with the same SHA-256 (`contentHash`: the bytes are in the library under another item), then under the media roots bound on this box the same relative path under a bound root (method `rootBinding`; the asset's own root first), then for library and managed media a file with the same SHA-256 (`contentHash`, files of the same name first), else a file with the same name found exactly once (`fileName`) → `RelinkReport {checked, relinked: [{asset, name, method, location}], ambiguous: [{asset, name, candidates}], notFound, statusChanged}`;
  - **client folder match**: `POST …/media/match` (`MediaMatchRequest {files: [{name, size, relativePath?}], assets?}`) → `MediaMatchReport {matches: [{asset, name, file, by}], ambiguous, unmatched}`: a file whose relative path ends like the asset's known path (at least a folder and the name, `by: relativePath`), else the only file with its name (`fileName`). Nothing changes: upload each match with `replaces`;
  - **bulk re-root**: `POST …/media/reroot` (`RerootRequest {from: {root?, prefix}, to: {root, prefix}, onlyExisting (default true), dryRun?}`): every asset linked under `from.root` in the folder `from.prefix` (or, without `from.root`, whose original absolute path starts with `from.prefix`, ignoring case and slash direction) gets the same rest of its path under `to.root` and `to.prefix` (method `rootBinding`), only where that file exists on this box unless `onlyExisting: false` → `RelinkReport`.
- **Storage** (`GET /api/v1/codex/storage`, `CodexStorage`): the `disk` (`total`, `available`, `keepFree`), the media `library`'s own figures (`LibraryUsage {bytes, items, trashItems, trashDays}`: its items and its trash), per collection (`CollectionStorage`: `documents`, `documentBytes`, `mediaBytes` of the library items its assets use, `uniqueMediaBytes` of those only it uses, `assets`, `missing`: assets whose file can't be found on this box), every media item of the library (`media`), media items used by more than one collection (`shared`), those no document uses (`unreferenced`: not marked in use; the Codex never deletes them), files left in the old managed store (`managed`), the trashes (`trash`: item trash entries and bytes, deleted collections and their bytes, `mediaBytes` of library items used only by trashed documents and deleted collections), stored thumbnails and uploads in progress (each `FileUsage {files, bytes}`). Thumbnails of media the Codex no longer has are removed hourly.

### Search

**Search** (`GET /api/v1/codex/search?q=&collection=&kinds=&limit=`, any paired client → `SearchResults {hits, total}`): the documents matching `q`, best first, from an in-memory index the server keeps up to date with every change (a search always sees the documents as they are, its own edits included). Scope: this box's active collection by default, `collection=<id>` one collection (`404` when it isn't in the Codex, e.g. in the collection trash), `collection=all` every collection (never the collection trash or the item trash). `kinds` (comma-separated) narrows it to some of what is searched: `presentation` (name, details: song title, artist, authors, publisher, CCLI number, category, scripture reference; group names, slide labels, slide text, slide and presentation notes), `library`, `playlistNode` (playlists and folders), `mediaAsset` (name, the original file reference), `theme` (name, template slide names), `prop` (name, slide text), `message` (name, text), `timer`, `macro`, `stageLayout` (names). `limit`: 1–500, default 50; `total` counts every match. Matching ignores case and the accents of Latin letters (`é` = `e`, `ß` = `ss`), and apostrophes inside words (`don't` = `dont`); every word of `q` must match the start of a word somewhere in the document (`gra` finds "Grace"); `"…"` is a phrase: whole words, in that order, in one field (while its closing quote is missing, the last word is matched as a start). Names rank first (a name that is the query, then one that starts with it, then names containing the words), then details, groups, labels and template names, then origins, slide text and notes; whole words before starts of words; equal ones by name. A hit (`SearchHit`) has the document's `kind`, `id`, `collection` and `collectionName`, its `title`, the `field` the snippet comes from (`name`, `details`, `group`, `label`, `text`, `notes`, `template`, `origin`), the `snippet` (`SnippetPart[]`: pieces of text, the matching words with `mark: true`; line breaks shown as ` / `, `…` for text left out) and, for a presentation, where: `slideIndex` (0-based over all slides in document order, as `SlidePosition`; a group's first slide), `slide` and `section` (for a theme's template slide only `slideIndex`). `400` with `field` for a missing or too long `q` (over 500 characters), an unknown `kinds` entry, a bad `limit` or `collection`. On a show box, see [Show boxes](#show-boxes).

<a id="settings-backups"></a>
### Settings backups and restore

- **Settings backups** (kept on the box that holds the Codex; on a show box the backup routes answer `409 codexElsewhere` naming the Codex box, but `POST …/backups/snapshots`, which offers the show box's own settings, see [Show boxes](#show-boxes)). The Codex keeps **backup sets**, one per product and machine: Vesper's per box (`product: "vesper"`, `machine`: its server ID), Oriel's per paired client (`"oriel"`, its key's id; `local` for the server machine's own clients). A set (`BackupSet {id, product, machine, name, fingerprint?, createdAt}`) holds **snapshots** (`SnapshotSummary {id, set, seq, takenAt, reason, by, digest, items, bytes}`; `reason`: `scheduled`, `change`, `manual`, `beforeRestore`, `upload`), each a list of items (`SnapshotItem {key, kind, id?, name?, schemaVersion, sha256, size}`) whose bytes are kept once by their SHA-256; every item carries its own `schemaVersion`. A snapshot holding the same items as the set's newest isn't made again: that one is answered (`SnapshotTaken {snapshot, created: false}`). A Vesper box's snapshot holds its own settings: screens, looks, show settings, masks, video and audio inputs (`portable/<kind>/<id>.json`), its output, input and media root bindings, audio device and font substitutions (`machine/<kind>/<id>.json`), its name and server ID (`machine/server.json`) and Vesper Transept's settings (`machine/transept.json`, kind `transept`: the setting, program format, cameras and their presets, scenes, the buses and the transition; its secrets never, such as the streaming destinations' keys when they come: a restore keeps the box's own); **never** device identities (`machine/site-member/`, `machine/codex-member/`, the Site Manager's folder), `machine/site.json` (the PIN hash), `clients.json`, tokens, keys, `cache/`, `machine/codex.json` (the box's Codex role and assignment), fonts, media or collection content. This box's settings are snapshotted daily, about 10 minutes after they last changed (looked at every minute), and on demand (`POST /api/v1/codex/backups/snapshots`, admins, audited as `codex.backupNow` → `201 SnapshotTaken`, `200` when nothing changed). Kept per set: the newest 10, plus the newest of each of the 14 most recent days that have snapshots and of each of the 8 most recent weeks; blobs no snapshot names go. A show box offers its own settings to the site's Codex over the box-to-Codex link on the same schedule (and on demand: `POST …/backups/snapshots` on the show box is sent there); the Codex takes an offer only for the device it came from (never the Codex box's server ID, nor a server ID whose set another device of the site offered, unless the site lists that device as removed). `GET /api/v1/codex/backups` (`BackupSetSummary[] {set, snapshots, latest?, thisBox, yours}`) and `GET …/backups/{set}/snapshots` (newest first) are for every paired client; a snapshot's contents (`GET …/snapshots/{snapshot}` → `SnapshotContents {snapshot, items: [{item, content}]}`) are the site's admin actions, as are the preview and restore.
- **Restore** (admins). `GET …/backups/{set}/snapshots/{snapshot}/preview` → `RestorePreview {snapshot, currentAsOf?, changes, unchanged, summary, restart}`: per item what restoring would do to the box (`RestoreChange {key, kind, id?, name?, change: added|changed|removed, restart?}`; `removed`: the box has it, the snapshot doesn't), compared with the box it would be restored onto: `?target=<server ID>` as in `RestoreRequest.target` (absent: the set's own box). Onto this box: its settings now; onto a show box: that box's newest snapshot here (`currentAsOf`; `409` for a box that never offered its settings). And in words (`"3 screens, 2 looks changed; 1 output binding added"`). `POST …/snapshots/{snapshot}/restore` (`RestoreRequest {items?, adoptServerId?}`, audited as `codex.restore`) restores every item (what the snapshot doesn't hold is removed) or the chosen ones by `key` (`400` with `field: items` for a key neither side has). All of it or nothing: should a file fail to be written, those written before are put back (`409`). First a `beforeRestore` snapshot of the box's settings is taken (or the newest is answered when it is the same): restoring it is the undo. The files are written (never over a document from a newer schema) and the data reloaded as `reloadData` does: screens, looks, outputs, show settings and the audio device apply at once, without a restart, and so do Transept's settings (its engine restarted with them, or stopped when they are off: video clients are told why, see [the video socket](#transept-video)); the server's name and font substitutions only after a restart (`RestoreResult {beforeRestore, applied, summary, restart, serverIdAdopted?}`, `restart` names them). The server ID stays; a restore never touches device identities. `RestoreRequest.target` names the box to restore onto by its server ID (absent: the set's own box). Onto the Codex box itself the restore runs at once (`200 RestoreResult`). Onto a **show box** it is **queued**: `202 QueuedRestore {id, set, snapshot, target, targetName, items?, adoptServerId?, state, queuedAt, updatedAt, expiresAt, by, error?, result?}`; the Codex tells the box at once and the box takes it (it also asks at each poll, every 30 s), offers its `beforeRestore` snapshot (the undo), writes the files and reloads, and reports back. `state`: `queued`, `applying`, `applied` (`result` is the `RestoreResult`, `serverIdAdopted` for a replacement box), `failed` (`error` says why), `expired` (the box didn't ask within 24 hours), `cancelled`. `GET /api/v1/codex/backups/restores` lists them (newest first), `GET …/restores/{id}` reads one (both: any paired client, not audited), `DELETE …/restores/{id}` cancels one still `queued` (admins; audited as `codex.cancelRestore`); `codexChanged {restores}` when one moves on. One restore per box waits at a time (`409` for a second); the snapshot a queued restore waits to restore is never pruned meanwhile; a box that never offered its settings (no set with its site fingerprint) can't be a target (`409`). A **replacement box** restoring an old box's set may take over the old box's server ID (`adoptServerId: true`), only once the site lists the old box as removed (`409` otherwise, also for a box that wasn't a machine of the site); the IDN device identity is always the new box's own. Oriel's sets are restored by Oriel (`409`).
- **Oriel's preferences** (each client its own, any paired client): `PUT /api/v1/codex/backups/oriel` with `OrielPreferences {schemaVersion, preferences}` (a JSON object, at most 1 MiB; `400` with `field: preferences` otherwise) → `201 SnapshotTaken` (`200` when unchanged); `GET /api/v1/codex/backups/oriel[?snapshot=]` → `OrielPreferencesBackup {schemaVersion, preferences, snapshot}`, the newest or the given snapshot's (`404` none). **Taking over another computer's preferences:** `GET /api/v1/codex/backups/oriel?set=<set>[&snapshot=]` answers another Oriel set's (any paired client, no admin needed; `404` for a set that isn't Oriel's: a box's settings stay the admins').

<a id="codex-export"></a>
### Export and import

The Codex's protection without replicas (admins only, but the reads `GET …/export/settings` and `GET …/export/scheduled`, which need a paired client like the site's other reads and are not audited; capability `codexExport`; on a show box `409 codexElsewhere`). **Documents only, never media:** an export holds every collection (its documents and change log) and the settings backups (sets, snapshots, their blobs), and on the site's server the site's Site Manager folder (always in a scheduled export, in a manual one only when asked); **media files are not in it, so the media folder needs its own backup** (e.g. a copy of the Codex's library folder on a NAS). Media references stay as they are (library items by ID and SHA-256): after an import they are missing until their files are back, then the relink search (`POST …/media/search`) finds them by SHA-256, in the media library or under a media root. Every answer about exports says so (`mediaIncluded: false`, `note`; the download's `X-Codex-Media-Included: false` and `X-Codex-Export-Note` headers).

- **The file** is an IDN backup (`idn_open_protocol::backup`, kind `vesper-codex`; Argon2id and ChaCha20-Poly1305 with the passphrase; at most 512 MB of files, more answers `409`) holding `export.json` (`ExportManifest {format: "vesper-codex", formatVersion, createdAt, reason, codexId, serverId, serverName, version, collections: [ExportedCollection {id, name, documents, seq, lastChangeAt?}], backupSets, snapshots, site, mediaIncluded}`), `codex/codex.json`, `codex/collections/<id>/…`, `codex/backups/…` and, on the site's server (a scheduled export always; a manual one only with `includeSite`), `site/site-manager.idnbackup`: the running Site Manager's own backup (IDN's `host::Handle::backup`, kind `site-manager`: its folder without what IDN leaves out and a consistent copy of its open database), with the same passphrase. Not in it: the item and collection trashes, uploads, thumbnails, the media library, anything of `machine/`. Passphrases have at least 8 characters (`400` with `field: passphrase`).
- **Manual export:** `POST /api/v1/codex/export` with `CreateExport {passphrase, includeSite?}` (its own passphrase, never the stored one) → the file (`application/octet-stream`, `Content-Disposition: attachment; filename="vesper-codex-<date>.vcodex"`). **The site's identity only when asked:** `includeSite: true` adds the Site Manager's folder (manifest `site: true`); absent or `false` (the default) leaves it out, even on the site's server. Asked on a box that doesn't run its site's Site Manager it answers `409`. Oriel offers it as a tick box "Include the site's identity", off by default (owner, 2026-11-23). Scheduled exports on the site's server always include it.
- **Scheduled exports:** nightly at `time` (the Codex box's local time, `00:30` by default: before the cloud backup's window opens, which copies an export made later only the night after) into `folder` (an absolute path on the Codex box: a USB drive, a NAS mount; default `<data>/codex/exports/`), encrypted with a passphrase an admin stored, keeping the newest export of each of the `keepNightly` most recent days that have exports (7) plus of each of the `keepWeekly` most recent weeks (4); only files named `vesper-codex-<date>.vcodex` are pruned. A box that was off at the time exports when it is back. `GET /api/v1/codex/export/settings` → `CodexExportStatus {settings: CodexExportSettings {enabled, folder?, time, keepNightly, keepWeekly}, folder, passphraseSet, active, problem?, last?, nextAt?, mediaIncluded, note}`; `PUT` with `UpdateExportSettings` (the fields to change; `folder: ""` the default; `400` with `field`). **The stored passphrase** (`PUT /api/v1/codex/export/passphrase` `SetExportPassphrase {passphrase}`, `DELETE` clears it; both → `CodexExportStatus`) is kept on the Codex box only (`machine/`, readable by the server's user alone: mode 0600 on Linux; on Windows a protected ACL for SYSTEM, the Administrators and the server's account), never answered back (only `passphraseSet`), never logged or audited, never in a settings snapshot or an export. **Without one no scheduled export runs** (`active: false`, `problem` says why). A scheduled export that failed (the folder can't be written, a drive gone; each try first writes a small file into the folder) is tried again 30 minutes later, or at once when the settings or the stored passphrase change; `nextAt` says when. `GET /api/v1/codex/export/scheduled` → `ScheduledExport[] {file, createdAt, bytes}`, newest first. `codexChanged {parts: ["exports"]}` tells clients to read both again: after every scheduled export (made or failed: `last`, `nextAt`, `problem`), and when the settings or the stored passphrase change.
- **Import:** upload the file (`POST /api/v1/codex/export/imports`, the file as the body → `201 ImportUpload {id, bytes, expiresAt}`; kept an hour, `DELETE …/imports/{id}` drops it), preview it (`POST …/imports/{id}/preview` with `OpenImport {passphrase}` → `ImportPreview {id, manifest, sealedAt, collections: [ImportCollection {collection, comparison, here?, active, tooNew}], backupSets: [ImportBackupSet {id, product, machine, name, snapshots, present}], site, mediaIncluded, note}`; `comparison`: `new`, `same`, `newer` / `older` (by the newest change), `inTrash` (in this Codex's collection trash: restore it or delete it for good first)), then apply it (`POST …/imports/{id}/apply` with `ImportRequest {passphrase, replace?, skip?, backups?, site?}` → `ImportResult {added, replaced, skipped, backupSets, snapshots, siteStaged, restartNeeded, stopFirst?, mediaIncluded, note}`; the upload is used up). A wrong passphrase or a damaged file answers `400` with `field: passphrase`; a file that isn't a Codex export `400`; one from a newer format `409`. **Defaults:** collections not in this Codex are added (unless in `skip`); a collection that is here is kept unless named in `replace` (not the one this box shows: `409`, assign another first): its current copy goes to the collection trash first, as a collection of its own named "… (before import)" (restoring it is the undo), the collection keeps its ID and its change log, which logs every document the import added, changed or removed (`documentChanged` with `collection`; show boxes following it catch up as after any edit); settings backup sets this Codex lacks (by ID and by product and machine) are added with their snapshots (`backups: false` leaves them), sets it has are kept. New collections come with their change log as exported; the Codex keeps its own ID, so show boxes that followed the exported Codex compare everything once. `codexChanged` (`status`, `collections`, `collectionTrash`, `backups`) as for any change; the search covers the imported collections at once.
- **The site's identity** (`site: true`, on the site's server only; `409` elsewhere, `400` with `field: site` for a file without one): the file's Site Manager backup is staged through the running Site Manager (IDN's `host::Handle::stage_restore`, before anything else of the import changes; the file's API keys and login tokens stay valid) and **takes the site's place at the server's next start** (`409` when other machines have joined the site or its Site Manager isn't running; IDN sets it aside at the start when a machine joined since, or after a week): `siteStaged: true`, **`restartNeeded: true`**, and `stopFirst` when a program that still uses the folder must be stopped before that start (in words, to show as they are). Audited as `codex.export`, `codex.exportSettings`, `codex.exportPassphrase` (whether set, never the passphrase), `codex.importUpload`, `codex.importPreview`, `codex.import`, `codex.importDrop`.

<a id="version-history"></a>
### Version history

The Codex keeps earlier versions of each collection's **presentations and playlists** (other kinds have no history; the trash keeps deleted documents). **Themes, macros and libraries (shelves)** keep their last 20 copies the same way (every replace counts; when the document it replaces is the same as a copy already kept, that copy is kept again as of now instead of a second one, so undo steps walking back don't push older copies out and a copy counts from its latest replace; none older than 90 days, whatever the settings below), for undo (an action they stored comes back as it was, [Actions](#actions)). Themes' and libraries' copies are listed, read and restored as versions by the routes below; macros' are not (`400` below), and have no history UI. When the writer replaces one, the stored document is kept as a version (`<collection>/history/<kind>/<id>/<version>.json`, on the Codex box only: never in a show box's copy, an export or a package), **at most one per `minIntervalMinutes`** (the edits of one sitting make one version), the newest `keep`, none older than `maxAgeDays` (pruned at each new version and hourly).

- `GET`, `PUT /api/v1/codex/history/settings`: `HistorySettings {keep (1–200, default 20), maxAgeDays (1–3650, default 90), minIntervalMinutes (0–1440, default 10)}` (reading: any paired client; `UpdateHistorySettings` with the fields to change: admins, audited `codex.historySettings`; `400` with `field` out of range; the histories are pruned to the new bounds at once).
- `GET /api/v1/codex/history/{kind}/{id}` (`kind` `presentation`, `playlistNode`, `theme` or `library`, else `400`): `DocumentVersions {collection, kind, id, current?, versions, settings}`, the box's active collection's document; `current` is its revision now (absent when it is deleted: its history stays, and comes back with a restore from the trash). Each `DocumentVersion {id, savedAt, revision, name, size, replacedBy}` (newest first; `replacedBy` is the `ChangeBy` of the change that replaced it).
- `GET …/{kind}/{id}/{version}`: `DocumentVersionContent {version, document}` (`404` for an unknown version).
- `POST …/{kind}/{id}/{version}/restore` (a content edit: any paired client): the version becomes the document again **as a new change** (validated, logged, `documentChanged {change: changed}`), and the version it replaced is kept first whatever the interval, so the restore can be undone the same way. A presentation keeps its current library and place in it, a playlist its current folder, place, date and `keep`, a theme its folder and place, a library its place (a folder's version can't become a playlist or the other way round: `409`). → `VersionRestored {collection, kind, id, revision, kept?}` (`kept`: the version that holds what was replaced; absent when the version is what the document is now, and nothing changed). A deleted document: `409` (restore it from the trash first).
- On a show box the list, a version and a restore are forwarded to the Codex (write-through); the settings answer `409 codexElsewhere`.

<a id="packages"></a>
### Vesper packages

A **Vesper package** holds a whole collection with its media (a **Codex export file**, `.vespercollection`: Oriel's Export ▸ Back Up Codex… and Import ▸ Codex Export File…) or one playlist with what it uses (a **playlist package**, `.vesperplaylist`: File ▸ Package Playlist…), to move to another Codex (another box, another church). Unlike the encrypted [export](#codex-export) it carries media and is not encrypted (it holds content only: no settings, no site, no secrets). Made and imported on the Codex box (a show box answers `409 codexElsewhere`).

**Format (version 1).** A zip (entries stored, not compressed) of:

| Entry | |
|---|---|
| `vesper-package.json` | `PackageManifest {format: "vesper-package", version: 1, kind: collection \| playlist, createdAt, source {id, name, description?, server, serverVersion}, playlist?, playlistName?, documents, media, missing, origin?}` (`origin`: see *From another program* below) |
| `documents/<kind>/<id>.json` | each document as the Codex stores it; listed in `documents` as `PackageDocument {kind, id, name, path, sha256, size}` |
| `media/<sha256>/<name>` | each media file once (assets with the same bytes share it); listed in `media` as `PackageMedia {name, path, sha256, size, assets, omitted?}` (`omitted`: listed, but the file isn't in the zip: see Send to below) |

`missing` lists the assets whose file wasn't on the Codex box (`PackageMissing {asset, name, reason}`: their documents are in it, shown missing after an import until relinked). A reader refuses a newer `version` (`409`) and ignores entries the manifest doesn't list. A collection holds its libraries, presentations, playlists (parents first), themes, media assets, media bins, global groups, timers, messages, props, stage layouts, clear groups and macros (not media roots, which are per box: the files they point at are in the package). A playlist package holds the playlist (at the top level) and every document its items reach through the IDs they hold: presentations, their libraries, themes and global groups, media assets, timers, messages, props, stage layouts, clear groups, macros. Each asset's file is taken from wherever it is on the Codex box (the media library, the old store, a media root, a theme's folder).

- **Who:** `GET /api/v1/codex/package-settings` → `PackageSettings {backup, import}` (any paired client), each the least site role (`operator`: operators and admins, the default; or `admin`) that may back up a collection (make its package) and import packages. `PUT` with `UpdatePackageSettings {backup?, import?}` (omitted fields kept; `viewer` is `400` with `field`) → `PackageSettings`: the site's admin only, audited `codex.packageSettings`, kept on the Codex box (`<data>/codex/package-settings.json`; on a show box the `GET` is forwarded there, the `PUT` answers `409 codexElsewhere`). A site viewer may do neither; a refusal is `403`, audited. The encrypted export stays the admins' whatever these say.
- **Make one:** `POST /api/v1/codex/packages` with `CreatePackage {collection?, playlist?, items?, omitMedia?}` (`collection` defaults to the box's active collection; `playlist` a playlist, not a folder: `400` with `field: playlist`; `items` picked presentations and playlists, a `selection`: see [Several Codexes](#several-codexes)) → `201 PackageInfo {id, fileName, size, manifest}`. The whole collection (backing up) needs the role `PackageSettings.backup` names (audited `codex.package`); a playlist any paired client's. The file waits an hour: `GET /api/v1/codex/packages/{id}/file` (`application/zip`, `Content-Disposition` with `fileName`, `Range` answered; the key may be in the query like other downloads).
- **Import** (the role `PackageSettings.import` names, audited `codex.packageUpload`, `codex.packageImport`; also for `DELETE`): `POST /api/v1/codex/package-imports` with the file as the body (no size limit of its own: it must leave the free space the Codex keeps, 5 % of the disk plus 2 GiB, checked against `Content-Length` before the body is read and again while it is written: `507 insufficientStorage`; a partial file never stays) → `201 PackagePreview`, after checking it: the format and version, every entry where a package puts it (a document's ID a UUID, a media file's SHA-256 64 lowercase hex digits and its `name` one plain file name: no folder, root, drive or `..`), no entry listed twice, each entry's size as listed, at most 200,000 documents and 512 MiB of documents, **every listed entry's SHA-256** (documents and media), each document's ID, and no document of a newer schema than this server reads (`409`); a damaged, oversized or foreign file is `400` with why, and isn't kept. `PackagePreview {id, manifest, mediaBytes, sameCollection?, comparedWith?, items}`: `sameCollection` is a collection of this Codex with the package's source ID; `items` (`PackagePreviewItem {kind, id, name, class, existing?, defaultChoice?}`) classifies each document against `comparedWith` (`GET …/package-imports/{id}?collection=` compares with another; default `sameCollection`; none: every item `new`) by the **collision model** below. `mediaBytes` doesn't count omitted files. The upload is kept an hour (`DELETE …/package-imports/{id}` drops it; the Codex's upkeep removes made and uploaded packages left longer).
- **Collision model** (`PackageItemClass`; the one set of rules of every import into a collection: packages, Send to, and importers of other programs' files):
  - `identical`: the collection has the document's ID with the same content: left alone, silently. A playlist or presentation is compared as it would replace the current one (keeping its folder or library and place), so a playlist package's unchanged playlist (held at the top level) is `identical`; a media asset is compared without what is its box's own (location, status, probe, preparation, relinks) and by its file's SHA-256, so the same file packaged on another box is `identical`.
  - `new`: neither its ID nor its name (below) is there: added **with its ID**.
  - `conflict`: the collection has its ID with other content. The choice (`CollisionChoice`): `replace` (as a [history](#version-history) restore does: a playlist keeps its folder, place and `keep`, and its date unless the package's has one, a presentation its library and place; the current version stays in its history), `keepExisting` (the default) or `keepBoth` (the package's document gets a **new ID** and its name the suffix ` (imported)`, numbered when taken: ` (imported 2)`).
  - `sameName`: its ID isn't there, but a presentation, playlist (not a folder), library, theme, clear group or macro (on a server's [look import](#looks): a look or mask) of the same name is (trimmed, any case; `existing {id, name}`). `keepBoth` (the default: added with its ID and the suffix), `replace` (it takes the existing document's ID and replaces it) or `keepExisting` (Skip: not added). A library defaults to `keepExisting`: its presentations go into the collection's library of that name (`mergedLibraries`).
  - **References follow.** Where a document's ID changes (a kept-both conflict's new ID; a same-name one that replaced or kept the existing document takes that one's ID), every reference to it in the package's other documents changes too: a kept-both playlist shows the kept-both presentations, a playlist sent with a same-name song kept shows the collection's song. An `identical` document isn't written: the collection's own one keeps its references.
- **Apply:** `POST …/package-imports/{id}/apply` with `ApplyPackage {collection?, name?, decisions?, conflicts?, sameName?}`: into `collection`, else a **new collection** named `name` (default: the playlist's or the source collection's name; " (imported)" added when the name is taken; everything is `new` there). The documents are classified again against the collection as it is now; `decisions` (`PackageDecision {kind, id, choice}`, by the document's kind and ID in the package) choose per item, `conflicts` and `sameName` for every other one of the class, and the rest get the class default. A decision for a document the package lacks is `400` with `field: decisions`; one for a `new` or `identical` document is ignored. A document added is validated as a restore from the trash is (one that can't be is left out with why); a playlist folder doesn't become a playlist or back (left out with why). Timers, messages, props and stage layouts are checked as their edits are (one that fails is left out with why). A media asset whose location (or its prepared original's) would name a file outside where its kind keeps files (a managed SHA-256 or extension that isn't a blob's name, a library item ID with path characters, a linked or theme path leaving its folder) comes in unresolved, to relink. Media files are checked again as they are taken into the media library (deduplicated by SHA-256 there; `503` when the box has no open media library, `507` when its disk lacks room for the files the library doesn't have, both checked before a new collection is made; a new collection made for an import that then fails is removed again) and their assets point at them (any media preparation is left behind: prepare again if needed). Everything is logged and announced as edits (`documentChanged`, by the importer), in two writes (content, then timers, messages, props and stage layouts). → `PackageImported {collection, created, added, replaced, same, kept, keptBoth, media, updated, keptHere, notRestored, skipped, tidied?, mergedLibraries}` (`same`: identical; `kept`: `keepExisting`; `added` doesn't count `keptBoth`; `tidied`: presentations and macros added or replaced with a new or changed action that failed its check clamped, its address cleared or left out, `{kind, id, name, reason}`, see [actions](#actions)). The upload is used up.
- **Who may import** is checked first; a signed-in user below the role gets `403` naming it (`Importing packages on this Codex needs the operator role (you are a site viewer)`).
- **From another program** (Oriel's Import ▸ ProPresenter Library…, desktop only). Oriel reads the ProPresenter library on the operator's computer (its data folder, `pro-import`), and the operator picks what to bring over by section (libraries and their presentations, playlists, themes, media bins, audio playlists, and each kind of configuration: groups, timers, stage layouts, props, messages, macros, clear groups; screens and inputs are listed, not imported). Looks and masks go to a Vesper server the user picks instead ([Looks](#looks): its screens matched, then the server's own [look import](#looks), before the package is sent); the themes and media they use go into the package, and a macro whose look kept-both or merged on that server is sent naming the look's ID there. Oriel makes the package itself (the format: crate `vesper-package`) with the chosen documents, what they use, and the media files they use read where ProPresenter keeps them (files the target's library has already are left out, as Send to does; files not on the computer are listed in `missing`), and uploads it to the chosen Codex. Its manifest's `origin` is `PackageOrigin {program: proPresenter, library, name}` (`library`: the library's identity, stable on that computer). Such an import records, per document, where it came from and two hashes at import (the incoming document's and the one written; a document's place, its use times and an asset's box-own fields left out) in `<collection>/imports.json` on the Codex box. A later import of the same documents into that collection compares both sides with them, with three more classes: `updated` (changed in the program, untouched here: replaced, the version here to its history; counted in `PackageImported.updated`, not `replaced`), `editedHere` (edited here, unchanged there: kept; `keptHere`) and `deletedHere` (deleted here since: not restored, `notRestored`; the choice `replace` restores it). Changed on both sides is a `conflict` (asked; `keepExisting` remembers the program's version as seen, so the next import keeps the one here silently); unchanged on both sides is `identical`; a document removed from the program's library isn't in the package and stays here. A document kept both gets the suffix ` (ProPresenter)` and keeps its ID; one that went into another document (a merged library, a same-name `replace` or `keepExisting`, a kept-both conflict's copy) is mapped there again on later imports. `GET /api/v1/codex/import-sources?collection=` → `ImportSources {collection, sources: ImportSourceSummary[] {program, library, name, documents, lastImport}}` (any paired client): the libraries imported into a collection (Oriel ticks the configuration only on the first import into it).
- **Send to** (Oriel's File ▸ Send to…: a playlist to another Vesper's Codex, driven by Oriel with its key for each server; the servers don't trust each other). Oriel asks the target `POST /api/v1/codex/media/have` with `MediaHave {sha256s}` (the playlist package's media SHA-256s; at most 100,000, each 64 lowercase hex digits, else `400` with `field: sha256s`; the import role, audited refusals) → `MediaHad {have}` (the ones its media library has), makes the package on the source with `omitMedia` = those (`400` with `field: omitMedia` for one that isn't a SHA-256; listed in the manifest with `omitted: true`, not in the zip), and uploads it to the target's `package-imports`. The target takes an omitted file from its media library by SHA-256 (the asset points at that item); a preview (and an apply) of a package that leaves out a file its library doesn't have is `409` naming the file and its SHA-256. Then preview, the user's collision choices and apply as above.

### PowerPoint import

A `.pptx` becomes a presentation in a collection (a content edit: any paired client, like uploads; on a show box `409 codexElsewhere`). **Keynote and Google Slides** come in as `.pptx` exported from them (Keynote: File ▸ Export To ▸ PowerPoint; Google Slides: File ▸ Download ▸ Microsoft PowerPoint). **Editable where possible, a picture of the slide as fallback** (owner, 2026-11-25):

- **Editable:** one slide per slide; text boxes and text placeholders become text elements (position, size, rotation, flips; font, size, colour, bold, italic, underline, strikethrough, caps, super/subscript, letter spacing; alignment, indents, bullets and numbering, line and paragraph spacing; insets, vertical anchor, shrink-to-fit; text shadow), pictures become picture elements (crop, stretch) whose files are taken into the collection like uploads (deduplicated by SHA-256, named `<presentation> <file>`), rectangles, rounded rectangles, ellipses, isosceles and right triangles and diamonds become shapes with their solid or gradient fill, outline and shadow; groups are flattened into place. Theme fonts (`+mj-lt`, `+mn-lt`) and colours (through the master's colour map, with their tint, shade, luminance and alpha) are resolved, and text inherits slide → layout placeholder → master placeholder → master text styles → the presentation's default text style. The layout's and master's own decorations are drawn under the slide's shapes (unless the slide or layout hides master shapes). Backgrounds: a colour becomes the slide's background colour, a gradient or picture a full-canvas element at the bottom. Notes become slide notes, PowerPoint sections become sections (else one section, "Slides"), hidden slides come in disabled, the title becomes the slide's label. The canvas is 1920 px wide, its height from the slide size (16:9 → 1080, 4:3 → 1440). Provenance: `import.source: powerPoint` on the presentation (with the file name as `documentPath`) and its slides.
- **Pictured:** what the model can't hold (charts, tables, SmartArt, embedded objects, freeforms and other shapes, lines and connectors, pattern and tiled fills, pictures in formats Vesper doesn't show such as EMF/WMF) is drawn from a **picture of the slide**, cut (a media fill's `crop`) to that object's box at its place in the stack, so the rest of the slide stays editable. The pictures come from **LibreOffice** (headless `soffice`, an optional program on the server: see `docs/PACKAGING.md`), one run for all slides that need one, each slide converted as its own one-slide package, with its own profile and a time limit; else, for the first slide only, the thumbnail the file carries (small); else the object is **approximated** (a shape as a rectangle with its text) or **left out**. The import never waits on or fails for the pictures. Server options: `--soffice FILE` (or `VESPER_SOFFICE`), `--no-slide-pictures`.
- **Not imported:** animations and transitions, video and sound (their poster picture is), linked (not embedded) pictures, vertical text and columns (shown as horizontal text), a rotated group's rotation; each is a note in the report.

`POST /api/v1/codex/imports/pptx?collection=&library=&name=&fileName=` with the file as the body (at most 1 GiB) → `202 PptxImportJob {id, collection, fileName, state, done, total, error?, report?, createdAt}`. `collection` defaults to the box's active one; `library` must be one of its libraries (default: the collection's **Imported Slides** library, made when missing); `name` defaults to the file's name. `400` with `field`: `fileName` for a Keynote file (`.key`: export it as `.pptx`), an old `.ppt` (save it as `.pptx`) or another ending (`.pptx`, `.ppsx`, `.potx`, `.pptm`, `.ppsm` are taken), `body` for a file that isn't a zip package, `collection`, `library`, `name` (over 200 characters). One import runs at a time and at most one more waits (each holds its whole file): a third answers `429 rateLimited` until one of them has finished; `state` goes `queued` → `reading` (`done` of `total` slides) → `pictures` → `media` (`done` of `total` files) → `saving` → `done` with `report`, or `failed` with `error` (nothing saved; media already taken in stay in the media library, unused). `GET /api/v1/codex/imports/pptx` lists the jobs (the last 20, newest first; kept in memory only), `GET …/pptx/{id}` one (`404`). The report (`PptxImportReport`): `presentation`, `name`, `library`, the canvas `width` / `height`, per slide (`PptxSlideReport`) its `number`, `title`, `editable` elements, the objects `pictured`, `approximated` (or left out) and other `notes` (each `PptxImportNote {kind, name?, detail?}`), `picture` (`libreOffice` or `thumbnail`) and `hidden`; totals `editableSlides` (nothing pictured, approximated or left out), `picturedSlides`, `media` files taken in, the `renderer` used and `rendererProblem` (why pictures couldn't be made when some were needed).

<a id="import-originals"></a>**The original file** (plan item C4, 2026-12-16). The `.pptx` itself is kept in the Codex's media library: a library item of kind `document` in the library folder `Originals` (never listed as media: `GET /codex/library` lists only video, picture and sound), attached (IDN's `attach`, role `original`) to the import's first new picture in slide order (else its first picture; a deck that brought no picture keeps it unattached). The attachment follows its picture in the library: a person deleting that picture in the library deletes the original with it, and both come back together from the library's trash. Media assets stay in the collection when slides or the presentation are deleted, so it survives those. The presentation records it as `originalFile {item, name, size, sha256?}`; the Codex marks it in use like media (while the presentation is in the collection or in Recently deleted), so the library asks before anyone deletes it. Duplicating a presentation doesn't carry it. Importing the same file again keeps one library item (the same SHA-256) that both presentations name. The report's `originalProblem` says why it wasn't kept, when it wasn't (this box's media library isn't open). It follows the library's backups and sync like any item. Routes:
- `GET /api/v1/presentations/{id}/original` (every box, any paired client) → `PresentationOriginal {collection, presentation, file, state}`: `state` is the item's `LibraryItemState` on this box (a show box: its cache, which keeps an original only once fetched there); `404` when the presentation keeps none.
- `GET /api/v1/codex/collections/{c}/presentations/{p}/original` (any paired client) → the file (`Content-Disposition: attachment`, its name); `404` when the presentation keeps none, `409` when the library has no such item any more or its file isn't on this box. On a show box `409 codexElsewhere`.
- `DELETE …/original` (admins, audited as `codex.removeOriginal`) → `OriginalRemoved {presentation, deleted}`: the presentation no longer keeps it (a content edit through the Codex writer), and its item goes into the library's trash unless another document of the Codex still names it (`deleted: false`). On a show box `409 codexElsewhere`.

### Show boxes

A server that joins another server's site (see [Site](#site)) whose server hosts the Codex becomes a **show box**. It finds the site's Codex (the site's media library named `Codex`, then the link's `hello`), puts its own Codex to sleep (`role: dormant`: kept intact on disk, read only, still shown while the first copy arrives), copies the Codex's first collection (or the one assigned to it) into `codex-cache/`, and from then on shows that copy (`role: client`; its own Codex's active collection in `dormantCollection`). Leaving the site (or being removed from it) wakes the box's own Codex: `role: host` again, its collection shown again (the copy stays in `codex-cache/`).

- **Following the Codex.** The box follows the collection's changes as they happen (the Codex tells it; it also asks every 30 s), and each applied change is announced like an edit (`documentChanged` with `collection`; the show follows: an edited live slide re-renders, a deleted one stays on screen until the next trigger). If the Codex can't be reached the box keeps showing what it has and says so in `sync`.
- **Media.** Live output always plays from the box's own disk and never waits on the network: the media library items the box's playlists and media bins use (directly, or through the presentations they hold) are copied to it ahead of time (IDN's library cache, `codex-cache/media/`, 32 GiB by default, `vesper --codex-cache-gib`; unscheduled copies are removed, least recently used first, when it needs room); anything else is copied when a cue that uses it is triggered (or its presentation becomes the current one). Until a file is on the box its `availability` is `copying` (`GET /codex/collections/{id}/media`, media bin items), the cue behaves like missing media, and triggering it sends a `still copying` notice.
<a id="kept-playlists"></a>
- **Which come first, and which are kept.** Copied first: playlists whose `serviceDate` is from today to 14 days ahead (the soonest first; one without a time before those of that day with one), then yesterday's; then those with `keep` for this server; then those used on this server in the last 14 days, the latest first; then the rest and the bins. The day is the one of the clock of the server that copies. Used: something of the playlist was live here (a slide or an audio track of it, or any of its items triggered), or it was open on the Show page of a client of this server (presence, place `show`) for a minute. With `PUT /api/v1/codex/keep` `{keep: "upcoming"}` (`SetCodexKeep`; admins, audited `codex.keep`; → `CodexStatus`) the rest isn't copied ahead of time or kept, only the bins and what is live, last triggered or open on this server; the default `all` keeps every playlist's. On the box that hosts the Codex the setting does nothing: all its media are there. A restore of the library brings files back in the same order. Picked playlists in a package (Send to, Open from) carry their date and not their `keep`; a whole collection's carry both.
- **Sync status** (`CodexSync`, `GET /codex`'s `sync`): `reachable` (the Codex answered the last exchange), `serverId`, `name` (once heard from) and `fingerprint` of the Codex's box, `lastSync` (RFC 3339), `seq` (the change-log position the box's copy is at), `codexSeq` (the Codex's, as last heard), `behind`, `problem?` (why it isn't following: the Codex unreachable, a collection no longer there, a Codex writing a newer schema than the box reads; a document of such a schema isn't copied: the box keeps showing its older copy and fetches it once it is updated), and `media` (`CodexCacheStatus {pinned, cached, copying, missing, failed, bytes, capBytes}`). `codexChanged {parts: ["status"]}` when it changes meaningfully (reachability, positions, problem, the media counts; not on every byte copied).
- **Write-through edits.** Content edits on a show box go through to the site's Codex: the routes of libraries, presentations, playlists, themes, media bins, global groups, timers, messages, props and stage layouts that change something, the item trash (`GET /codex/trash` and restoring from it) and the relinks (`…/media/{asset}/relink`, `…/media/match`, `…/media/reroot`) are forwarded over the [box-to-Codex link](#box-to-codex-link) as they came (the `If-Match`, `Content-Type` and `X-Client-Id` headers, the body), with the client that sent them (its key's id and name) and the box (its server ID). The Codex runs them as a local REST request of that client on the collection the box shows: the same validation and errors, `If-Match` checked against the Codex's revision (`409` with `current`, unchanged, when another box or client changed the document meanwhile), and the change log names the client and the show box (`by.machine`). The Codex's answer comes back unchanged (status, body, `ETag`), and only after the box's copy has taken the change, so the client reads its edit from the box at once (with `documentChanged` as for any change of the copy). While the Codex can't be reached these routes answer `503 unavailable` (the message says edits need the site's server); the show keeps playing from the box's copy; nothing is queued. A forwarded request waits at most 20 seconds for the Codex's writer (a long import or export holds it) and is then answered `503 unavailable` (busy) without being applied, before the box stops waiting (30 seconds): a `503` means the edit was not made, so trying again can't make it twice.
- **Uploads and Codex management go to the box that holds the Codex** (Oriel connects there for them): on a show box `…/codex/uploads…`, creating, changing or deleting collections, restoring or purging a deleted collection, emptying the trash, the relink search under media roots, the settings backup routes (lists, snapshots, preview and restore, queued restores, Oriel's preferences: send them to the Codex box; `POST …/backups/snapshots` still offers the show box's own settings) and the export and import routes answer `409 codexElsewhere` with `ErrorResponse.codex` = `CodexBox {serverId, name?, fingerprint?, addresses}` (`addresses`: the Codex box's REST base URLs the show box knows, e.g. `http://10.0.0.5:7878`; empty until the box has heard from the Codex since it started; `503 unavailable` without `codex` while the box doesn't know it at all).
- **Search** covers the box's copy of its collection itself; `collection=all` or another collection is asked of the Codex (`503` while it can't be reached).
- **Assignment.** `PUT /codex/assignment` copies the named collection of the site's Codex first (`400` with `field` for one the Codex doesn't have, `503` while the Codex can't be reached), then shows it as on the Codex box (`409 liveShow` unless confirmed).

<a id="content-between-codexes"></a>
### Content between Codexes

Content moves between Codexes only by hand (owner, 2026-12-19): Library ▸ Send to… and Open
from… (Vesper packages, [Several Codexes](#several-codexes)). Nothing syncs a collection's
documents, its bins or its media between Codexes, campuses or sites by itself. Each Codex keeps
its manual media bins as sets of its own media library (`vesper_codex::bin_sets`): a set an
administrator changes in the library's own tools is read back into the bin.

<a id="undo-moved-contents"></a>
**Undo of a delete that moved contents.** A playlist folder deleted with `contents=up` or
`move`, a media bin with `contents=move` and a bin folder with `up` or `move` say in their
answer what moved from where (`DeletedDocuments.moved`, `MovedContents`) and which trash entry
took the deleted documents (`trashEntry`; absent when nothing went to the trash):

```json
{"kind": "playlistNode", "documents": [{"id": "F", "...": "..."}], "trashEntry": "T",
 "moved": {"playlists": [{"id": "P", "from": "F", "sortKey": "a0", "to": null}],
           "bins": [], "items": []}}
{"kind": "mediaBin", "documents": [{"id": "B", "...": "..."}], "trashEntry": "T",
 "moved": {"playlists": [], "bins": [],
           "items": [{"from": "B", "to": "K", "items": ["I1", "I2"]}]}}
{"kind": "mediaBin", "documents": [],
 "moved": {"playlists": [], "items": [],
           "bins": [{"id": "B", "from": ["Motion", "Seasons"], "to": ["Seasons"]}]}}
```

Its Undo is `POST /api/v1/codex/trash/{trashEntry}/restore {"putBack": true}`: the folder or
bin comes back with its ID, and in the same change the playlists and folders still in the folder
they were moved to go back into it at their places (`sortKey`), and the items still in the bin
they were moved into leave it (the restored bin holds them again); what was moved on since stays
where it is (`TrashRestored.putBack`: how many went back). A bin folder moved `up` sends nothing
to the trash (a bin folder is no document): its Undo moves each bin back,
`PUT /api/v1/media-bins/{id} {"folder": from}`.

### Several Codexes

Every Vesper server keeps its own Codex, and a site may have several (owner, 2026-12-05). There is no main Codex: each Oriel picks the one its library works on, and each box of a site is set, one by one, to the Codex it shows.

- **The Codex a box shows** (`CodexFollow`: `site`, `own` or `other`): any Codex of the site. `site`, the default for a newly joined box, makes it a [show box](#show-boxes) of the site server's Codex (its own Codex dormant meanwhile, kept intact); `own` keeps its own Codex awake (`role: host`) and offers it to the site; `other` makes it a show box of another box's own Codex (`CodexConfig.followCodex`: that box's server ID and fingerprint). Whatever it shows, the box stays linked to the site's server for which Codex it shows, its settings backups and restores, presence and the list below. The choice is kept on the site's server and set there by the site's admin: `GET /api/v1/codex/box-codex` → `BoxCodex[]` (`{fingerprint, name, serverId, codex, shows?, online, lastSeen}`: every box that said hello to the site's Codex in the last 24 hours; `codex` is the server ID of the Codex set for it, `shows` the one it said it shows) and `PUT /api/v1/codex/box-codex/{fingerprint}` (`SetBoxCodex {codex}`: a `SiteCodex.serverId`, the site server's, the box's own, or another box showing its own; admins, audited `codex.boxCodex`; `404` for a machine that isn't a Vesper box of the site, `400` with `field: codex` for a Codex the site doesn't list) → `BoxCodex[]`. The site's server tells the box at once (`vesper.codex.follow_changed` over the link; its 30 s poll is the fallback); the box keeps the choice in `machine/codex.json` (`follow`, `followCodex`), so a laptop away from the site keeps showing its own. Switching to another Codex copies its first collection, then shows it. Elsewhere than the site's server both routes answer `409` (on a show box `409 codexElsewhere`). `GET /codex`'s `follow` says this box's; on a show box `sync.serverId` is the Codex it copies.
- **Another box's Codex.** A box showing its own serves it to the boxes that show it on its own channel in the site (the one its link to the site's server uses): `vesper.codex.hello`, `changes`, `index`, `docs`, `write`, `search` and its media library, and pushes `vesper.codex.changed` to them; anything else is the site server's. A box showing it finds it by its fingerprint and keeps that Codex's media in a cache of its own. While it is away the box keeps showing its last copy (`sync.reachable: false`, `sync.problem` says it is away) and the site's list shows it `online: false`; a Codex a box is set to show stays listed while its box is away.
- **The site's Codexes**: `GET /api/v1/codex/site` → `SiteCodexes {codexes, shown?, servers, problem?}`, each `SiteCodex {serverId, name, codexId?, addresses, siteServer, thisServer, online, lastSeen?}`: the site server's Codex, then the boxes showing their own (each says its server ID, name, Codex ID and REST addresses in its `hello`, and the Codex it shows, `shows`; `online` once heard from in the last 10 minutes). On a box the list is asked of the site's server over the link (`vesper.codex.site_codexes`; `problem` while it can't be reached), with the box's own marked `thisServer`; outside a site it is the server's own. `shown` is the server ID of the Codex the server shows (its own, or the one it copies). Besides the boxes heard from, the list has any Codex a box is set to show whose box is away (`online: false`). `servers` (`SiteServer {serverId, name, shows?}`): every Vesper server of the site the site's server has heard from and that is still in the site, on or off, whichever Codex it shows: the ones a playlist's `keep` can name.
- **Oriel** reaches every Codex of the site over REST with its site key. The Library shows which Codex it is on and lists the others; picking one connects Oriel to its server (its library, edits and show), and the computer remembers the choice.
- **Copies between Codexes** stay plain copies: Send to (a playlist into another Codex) and **Open from** (picked presentations and playlists of another Codex's collection into this one), both through [Vesper packages](#vesper-packages) and their import's collision rules. Open from's picker: `GET /api/v1/codex/collections/{id}/items` → `CollectionItems {collection, presentations, playlists}` (each `CollectionItem {id, name, place}`: a presentation's library, a playlist's folder path; by name); the package: `CreatePackage.items` (`PackageItemRef {kind: presentation | playlistNode, id}`, not with `playlist`; any paired client, as a playlist's), a package of `kind: selection` holding the picked documents and everything they reach. On a show box both answer `409 codexElsewhere`.

<a id="box-to-codex-link"></a>
### The box-to-Codex link

Server to server, over IDN's file channel `channel/1` between the site's machines; not for clients.

- **The Codex's own site membership.** On the Codex box (the site's server), the Codex service joins its own site as an App member named `Codex` when the Site Manager starts (approved there at once; its identity in `machine/codex-member/`, kept across restarts and never in a settings backup). It is listed among the site's devices as `builtIn: true` (shown as "Codex (built-in)", never removable: `DELETE /api/v1/site/devices/{fingerprint}` answers `409`; owner, 2026-11-23) and serves the link; it doesn't count as another machine of the site (the box may still join another site, and the membership is put away while it is in one).
- **Requests.** On the Codex box one channel with the Codex's own membership answers Vesper's requests (`vesper.codex.hello`, `vesper.codex.changes`, `vesper.codex.index`, `vesper.codex.docs`; JSON, versioned) and the media library's; only devices the site lists are answered. The Codex sends `vesper.codex.changed` to the show boxes following a collection after each change (to the boxes that asked about it in the last 10 minutes), and `vesper.codex.restore_queued` to a box a settings restore waits for. A show box reports its clients and takes edit locks site-wide (`vesper.codex.presence`, `vesper.codex.lock`; the Codex pushes `vesper.codex.presence_changed`), uploads its own dormant collection (`vesper.codex.adopt`, `adopt_docs`, `adopt_finish`, `upload_begin`, `upload_chunk`, `upload_finish`; below), forwards its content writes (`vesper.codex.write`) and searches beyond its collection (`vesper.codex.search`), and offers its settings backups and takes queued restores (`vesper.codex.backup_offer`, `pending_restore`, `restore_begin`, `restore_result`).
- **Documents** travel as their files (the show box keeps them byte for byte, by SHA-256); the first copy (and a resync) compares the Codex's index with the box's files and fetches only what differs.
- **Firewalls.** Each box's channel listens on a UDP port the site's directory tells the others (a free one of IDN's media range by default). Where firewalls sit between buildings, the VPN must be routed without NAT, every box must reach the site's server's discovery TCP port, and boxes must reach each other's channel UDP port: set a fixed port on every box (`vesper --codex-channel-port <port>`) and open it for UDP, and for TCP with the same number (IDN's channel also listens on TCP and falls back to it after 3 s where UDP is blocked).

### Routes

| Route | |
|---|---|
| `GET /api/v1/codex` | `CodexStatus` |
| `GET /api/v1/codex/collections` | `CollectionSummary[]` |
| `POST /api/v1/codex/collections` | `CreateCollection {name, description?, color?, purpose?, sortKey?}` → `201 CollectionSummary` (`ETag`; admins) |
| `GET /api/v1/codex/collections/{id}` | `CollectionSummary` (`ETag`) |
| `PUT /api/v1/codex/collections/{id}` | `UpdateCollection` (`If-Match`) → `CollectionSummary` (admins) |
| `DELETE /api/v1/codex/collections/{id}` | `204`: into the collection trash (`If-Match`; `409` for the one shown here; admins) |
| `GET /api/v1/codex/collection-trash` | `DeletedCollection[]` |
| `POST /api/v1/codex/collection-trash/{id}/restore` | `CollectionSummary` (admins) |
| `DELETE /api/v1/codex/collection-trash/{id}` | `204`: gone for good (`If-Match`; admins) |
| `PUT /api/v1/codex/assignment` | `SetAssignment {collection, confirm?}` → `CodexStatus` (admins; `400` with `field` for a collection that isn't there; `409 liveShow` while something is live, unless confirmed; on a show box `503` while the site's Codex can't be reached) |
| `GET /api/v1/codex/collections/{id}/changes?since=&limit=` | `CollectionChanges` |
| `GET /api/v1/codex/trash` | `TrashItem[]` |
| `POST /api/v1/codex/trash/{id}/restore` | `RestoreTrash {putBack?}` (optional) → `TrashRestored` (`404` gone, `409` can't) |
| `DELETE /api/v1/codex/trash` | `TrashPurged` (admins) |
| `GET`, `POST /api/v1/codex/uploads` | `UploadInfo[]`; `CreateUpload` → `201 UploadInfo` |
| `GET`, `PUT`, `DELETE /api/v1/codex/uploads/{id}` | `UploadInfo`; a chunk (`Content-Range`) → `UploadInfo` (`409 UploadConflict`); cancel → `204` |
| `POST /api/v1/codex/uploads/{id}/finish` | `FinishUpload` → `201 UploadFinished` |
| `GET /api/v1/codex/blobs/{sha256}.{ext}`, `…/thumbnail` | the file (`Range`, `ETag`); its 320 px JPEG |
| `GET /api/v1/codex/storage` | `CodexStorage` |
| `GET /api/v1/codex/collections/{id}/media?status=` | `CollectionMedia[]` |
| `POST /api/v1/codex/collections/{id}/media/{asset}/relink` | `RelinkTarget` → `RelinkedAsset` |
| `POST /api/v1/codex/collections/{id}/media/search` | `RelinkSearch` → `RelinkReport` |
| `POST /api/v1/codex/collections/{id}/media/match` | `MediaMatchRequest` → `MediaMatchReport` |
| `POST /api/v1/codex/collections/{id}/media/reroot` | `RerootRequest` → `RelinkReport` |
| `GET /api/v1/codex/fonts` | `LibraryFonts {fonts: LibraryFont[] {id, family, style, weight, path, state, boxes?: [{name, state}]}}`: the media library's fonts (IDN kind `font`, by family then weight), where each stands on this box (`local`, or on a show box `fetching`, `waiting`, …) and, on the box hosting the Codex, on each show box as it told at its last poll. A font goes into the library through the uploads (`POST /codex/uploads` with a font file's name, `.ttf`, `.otf`, …: into the library's `Fonts` folder, no media asset; `UploadFinished.font` instead of `asset`); every render box takes it in without a restart (show boxes keep every font of the library on their disk), nothing is installed into the operating system |
| `GET /api/v1/codex/library?q=&kind=&limit=` | `LibraryItems {items: LibraryItem[] {id, path, title, kind, size, sha256?, duration?}, total}`: the media library's items by path (never the collections' content files), for a relink to any of them (`{"type": "library", id}`); `q`: words of the path or title (any case), `kind`: `video`, `picture` or `sound`, `limit` 1–5000 (500); `400` with `field`; `503` while the library isn't open; on a show box `409 codexElsewhere` |
| `GET /api/v1/codex/library/duplicates` | `LibraryDuplicates {groups: DuplicateGroup[] {sha256, suggest?, suggestWhy, copies: DuplicateCopy[] {id, path, kind, size, added, used, holders, writable, uses: DuplicateUse[] {collection, name, bins}}}, unhashed}`: the media library's copies of the same file (videos, pictures, sounds), the copy the library suggests keeping (it prefers the one Vesper's media use; a hint) and why, where this Codex uses each copy, and how many files have no SHA-256 yet (copies among them not found yet). Nothing is merged by itself. `503` while the library isn't open; on a show box `409 codexElsewhere` |
| `POST /api/v1/codex/library/merge` | `MergeDuplicates {keep, drop}` → `MergeReport {merged, refused: [{id, why}]}`: each copy of `drop` merged into `keep` whole or refused with the library's reason (held in use by another program, on a share the library may only read, another file). A merged id answers as the kept item for ever: media assets naming it keep playing, unchanged; its file goes into the library's trash. The site's admins (audited `codex.mergeMedia`); on a show box `409 codexElsewhere` |
| `GET`, `POST`, `DELETE /api/v1/codex/dormant/upload` | `DormantUpload`; `StartDormantUpload` → `202 DormantUpload` (admins); cancel → `204` (admins). On a show box with a dormant collection (`404` otherwise) |
| `GET /api/v1/codex/search?q=&collection=&kinds=&limit=` | `SearchResults` (`400` with `field`; `404` for a collection that isn't there) |
| `GET /api/v1/codex/backups` | `BackupSetSummary[]` |
| `POST /api/v1/codex/backups/snapshots` | this box's settings now → `201 SnapshotTaken` (`200` unchanged; admins) |
| `GET /api/v1/codex/backups/{set}/snapshots` | `SnapshotSummary[]`, newest first |
| `GET /api/v1/codex/backups/{set}/snapshots/{snapshot}` | `SnapshotContents` (admins) |
| `GET /api/v1/codex/backups/{set}/snapshots/{snapshot}/preview` | `RestorePreview` (`?target=`) (admins) |
| `POST /api/v1/codex/backups/{set}/snapshots/{snapshot}/restore` | `RestoreRequest` → `RestoreResult` (this box), `202 QueuedRestore` (a show box; admins) |
| `GET /api/v1/codex/backups/restores` | `QueuedRestore[]`, newest first (admins) |
| `GET`, `DELETE /api/v1/codex/backups/restores/{id}` | one; cancel while `queued` (admins) |
| `GET`, `PUT /api/v1/codex/backups/oriel` | `OrielPreferencesBackup` (`?snapshot=`); `OrielPreferences` → `SnapshotTaken` (the client's own) |
| `POST /api/v1/codex/export` | `CreateExport {passphrase, includeSite?}` → the encrypted file (admins; the site's identity only with `includeSite`, `409` where the Site Manager doesn't run) |
| `GET`, `PUT /api/v1/codex/export/settings` | `CodexExportStatus`; `UpdateExportSettings` → `CodexExportStatus` (admins) |
| `PUT`, `DELETE /api/v1/codex/export/passphrase` | `SetExportPassphrase` → `CodexExportStatus`; clear it → `CodexExportStatus` (admins) |
| `GET /api/v1/codex/export/scheduled` | `ScheduledExport[]`, newest first (admins) |
| `POST /api/v1/codex/export/imports` | the file as the body → `201 ImportUpload` (admins) |
| `DELETE /api/v1/codex/export/imports/{id}` | `204` (admins) |
| `POST /api/v1/codex/export/imports/{id}/preview` | `OpenImport {passphrase}` → `ImportPreview` (admins) |
| `POST /api/v1/codex/export/imports/{id}/apply` | `ImportRequest` → `ImportResult` (admins) |
| `POST /api/v1/codex/export/imports/{id}/take-place` | `TakePlaceRequest {passphrase, withoutSite?}` → `TakePlaceResult {serverName, createdAt, imported, active?, settings, problem?}` (admins): a new server takes the place of the lost one whose scheduled backup it is: its site (staged), collections, settings backups, the collection it showed, its own settings and server ID; restart it next. `withoutSite`: not the site, which came back another way. `409` once other machines are in this server's site; `problem`: what didn't come back |
| `POST /api/v1/codex/imports/pptx?collection=&library=&name=&fileName=` | the `.pptx` as the body → `202 PptxImportJob` (see [PowerPoint import](#powerpoint-import)) |
| `POST /api/v1/codex/media/have` | `MediaHave {sha256s}` → `MediaHad {have}` (the package-import role; see [Vesper packages](#vesper-packages): Send to) |
| `GET /api/v1/codex/import-sources?collection=` | `ImportSources`: the other programs' libraries imported into a collection (see [Vesper packages](#vesper-packages): From another program) |
| `GET /api/v1/codex/imports/pptx`, `GET …/pptx/{id}` | `PptxImportJob[]`, newest first; one |
| `GET`, `DELETE /api/v1/codex/collections/{c}/presentations/{p}/original` | an imported presentation's original file; remove it (admins) → `OriginalRemoved` (see [The original file](#import-originals)) |

### Events

On the WebSocket, `{"type":"codexChanged","parts":["status","collections"],"collection":"…"}` says what to refetch, and `collection` names the collection concerned when there is one:

| part | refetch | when |
|---|---|---|
| `status` | `GET /codex` | the active collection, the counts, a show box's sync |
| `collections` | `GET /codex/collections` | a collection added, changed or deleted, or its counts changed |
| `trash` | `GET /codex/trash` | the item trash changed |
| `collectionTrash` | `GET /codex/collection-trash` | a collection deleted, restored or deleted for good |
| `media` | `GET /codex/collections/{id}/media` | library items the collection uses changed or vanished |
| `backups` | `GET /codex/backups` | a settings snapshot taken or removed |
| `restores` | `GET /codex/backups/restores` | a queued restore moved on |
| `exports` | `GET /codex/export/settings`, `GET /codex/export/scheduled` | a scheduled export made or failed; the export settings or the stored passphrase changed |

`documentChanged` carries `collection` for the documents of a collection (absent for the box's own: screens, looks, outputs). `cargo run -p vesper-server --example ws_probe -- --codex` prints a box's Codex status and collections and then these events as they come (see [Trying it](#trying-it)).

### Uploading a show box's own collection

A box that joined a site with a Codex keeps its own Codex dormant (`dormantCollection` in `GET
/codex`). An admin can upload that collection to the site's Codex as a **new** collection (G15;
`docs/MEDIA-BINS-CODEX-PLAN.md`):

- `GET /api/v1/codex/dormant/upload` → `DormantUpload {state, source, name, songs, collection?,
  collectionName?, documents, media, bytes (TransferCount {done, total}), error?, startedAt?,
  finishedAt?}`: `state` `idle` is the offer; `copying`, `done`, `failed` (with `error`),
  `cancelled`. `404` on a box without a dormant collection.
- `POST /api/v1/codex/dormant/upload` `StartDormantUpload {name?}` → `202 DormantUpload`
  (admins; `503` while the site's Codex can't be reached). Starting again resumes: the same
  collection on the Codex (never a second one), only what isn't there yet. A job belongs to
  the site's Codex it was started for: after the box leaves the site (or follows another
  site's Codex) the offer is `idle` again, and media sent to a collection the Codex no longer
  has are sent again. Uploading after such a leave and a rejoin of the same site makes a new
  collection (the box asks with `fresh` on `vesper.codex.adopt`), so changes the box made
  meanwhile reach the Codex; the earlier upload stays as it is. A start right after the job
  ended (a client saw `failed`) starts a new job. While a long job (an import, an export) holds the Codex's writer, the
  upload stops (`failed`, "busy") before its documents go in; starting again resumes.
- `DELETE /api/v1/codex/dormant/upload` → `204` (admins): stops it; what was copied stays. A
  job saved as `copying` that no thread runs (a restart, the Codex out of reach) becomes
  `cancelled` and isn't resumed. Starts and cancels are in the site's audit log
  (`codex.uploadDormant`, `codex.cancelDormantUpload`).
- `codexChanged {status}` when it starts and when it ends; poll `GET` while `copying`.

The box sends the documents first (their IDs kept; logged on the Codex as added by the box: client `server machine`, `machine` the box),
then each media file its assets use, through the Codex's resumable uploads, relinking the asset
(bytes the Codex's media library has already aren't sent). A document of a newer schema than
the site's server reads stops it with the reason. The box's own Codex is never changed. Over
the link: `vesper.codex.adopt`, `adopt_docs`, `adopt_finish`, `upload_begin`, `upload_chunk`,
`upload_finish`.

## Updates

The site's server is the **update channel** of the site's Vesper Launchers (G10,
`docs/LAUNCHER-PLAN.md`; capability `updates`). An admin uploads signed product packages; each
machine's Launcher reports its products, versions and health every 30 s and gets back the
actions queued for it in Oriel. Nothing is pushed: a Launcher needs no inbound port.

**Packages are signed with Ed25519 in minisign's format** (prehashed, minisign's default). The
signature's *trusted comment* names the package, and is signed too:
`vesper-package product=vesper version=0.2.0 platform=linux-x86_64` (`platform` is
`<os>-<arch>` as Rust names them: `linux-x86_64`, `windows-x86_64`, `linux-aarch64`). The
server accepts a package only when the signature holds for one of its update keys (the
compiled-in release key and `--update-key <file.pub>`); every Launcher verifies it again with its
own keys before installing.

| Route | |
|---|---|
| `GET /api/v1/updates/packages` | `UpdatePackage[]` `{id, product, version, platform, fileName, size, sha256, keyId, trustedComment, uploadedAt, source?}` (`source` `github`: brought in from GitHub by the server, below; absent: uploaded), by product and platform, newest version first |
| `POST /api/v1/updates/packages?file=NAME` | the package as the body (`application/octet-stream`, up to 4 GiB), its `.minisig` file base64-encoded in `X-Vesper-Signature` (admins) → `201 UpdatePackage`; `400` missing or refused signature (bad, tampered, unknown key, no `vesper-package` comment), `409` the same product, version and platform is already there |
| `GET /api/v1/updates/packages/{id}/file` | the package (`Range`, `Content-Disposition`) |
| `GET /api/v1/updates/packages/{id}/signature` | its `.minisig` text |
| `DELETE /api/v1/updates/packages/{id}` | (admins) → `204` |
| `PUT /api/v1/updates/launchers/{machineId}` | a Launcher's `LauncherReport` `{machineId, machineName, launcherVersion, platform, roles, products: LauncherProduct[], failedInstalls?: FailedInstall[], health: MachineHealth, mosaicDisplay?: {fingerprint?, port, version}}` (`mosaicDisplay`: Vesper Mosaic on the machine, as its loopback `GET box` answers, only while the machine's display box role has it: the site's server lists the box and reaches it with it; a report with neither `mosaicDisplay` nor the `display` role drops the machine's claim to a box; `failedInstalls`: "Add app" installs that failed, `{product, name, outcome: UpdateOutcome}`, newest first, one per product until it is added again: the product isn't managed there then, so its own `lastUpdate` can't say it) → `LauncherActions {actions, github?, localControl?, siteName?}`: what was queued for it, each given out once, `github` `{enabled, lastCheck?, intervalHours}`: this server checking GitHub for the releases it fills the channel with (the Launcher's window says when it last looked), and `localControl`: the site's "Local control of updates" (below; absent: on), and `siteName`: the site's name as it is now, which the Launcher shows and keeps (absent: this server runs no site). Only with **that machine's own Launcher key** (below), from the server machine, or with a key that may administer the site (`403` otherwise: another machine's Launcher key, or any client's key that can't administer); `400` when the body's `machineId` isn't the path's or it lists more than 32 products, `413` over 64 KB, `409` a new machine when 256 are known |
| `GET /api/v1/updates/launchers` | `LauncherEntry[]` `{report, lastSeenSeconds, online (reported within 90 s), pending, updates: AvailableUpdate[]}` (newer versions in the channel for the machine's platform), by machine name |
| `POST /api/v1/updates/launchers/{machineId}/actions` | a `LauncherAction` (`{"type":"update","product","version"}`, `{"type":"rollback","product"}` or `{"type":"install","product","version"}`, "Add app": a product the machine doesn't have; admins) → `202 LauncherEntry`; `404` unknown machine or product, `409` no such package for its platform, nothing to roll back to, or (install) the machine has it already, can't run it (platform, role: no Vesper server on a display box) or neither the channel nor GitHub has that version. An install only GitHub has is brought into the channel at once (the Launcher fetches it from GitHub itself if it is first) |
| `GET /api/v1/updates/github` | `GithubReleases {settings: GithubSettings, lastCheck?, lastSuccess?, error?, nextCheck?, added: string[], checking}`: the server's check of Vesper's releases on GitHub (below) |
| `PUT /api/v1/updates/github` | `GithubSettings {enabled, repository ("owner/name"), channel ("stable" / "beta"), intervalHours (1–168)}` (admins) → `GithubReleases`; checks at once when on; `400` a bad repository or interval |
| `POST /api/v1/updates/github/check` | (admins, body `{}`) → `202 GithubReleases` (`checking` true until a check started after it ends); `409` checking is off |
| `GET /api/v1/updates/settings` | `UpdateSettings {localControl}`: the site's update settings (`<data>/updates/settings.json`; none stored: `localControl` on) |
| `PUT /api/v1/updates/settings` | `UpdateSettings` (admins; audited as `updates.settings`) → `UpdateSettings`; every Launcher gets it with the answer to its next report |
| `GET /api/v1/updates/catalogue[?machine=ID]` | `Catalogue {products: CatalogueProduct[]}` `{product, name, stable?, beta?, platforms, sources ("channel", "github")}`: what "Add app" offers; with `machine`, only what that machine can run (its platform and roles) and doesn't have; `404` unknown machine |
| `POST /api/v1/updates/launchers/{machineId}/join-code` | (that machine's own Launcher key only; body `{}`) → `LauncherJoinCode {code, expiresInSeconds}`: a join code the site's server makes as the site's administrator (in the Site Manager's audit as `Vesper Launcher – <machine name>`), for the machine's IDN Node to join the site (`vesper-mosaic-display join CODE`, the Node embedded in Vesper Mosaic) when the Launcher makes it a display box. Single use, 10 minutes; the machine's waiting code from before is taken back. `403` another machine's Launcher key or any other key; `503` the Site Manager isn't running |
| `DELETE /api/v1/updates/launchers/{machineId}` | (that machine's own Launcher key only) → `204`: the machine leaves the site (`vesper-launcher leave`): its PC row goes as an admin's Remove in Vesper Site Manager ▸ Devices would take it, every key of the row revoked (the Launcher key itself and the PC's Oriel key), its sessions ended; audited as `pc/leave`. `403` another machine's Launcher key or any other key; `404` the machine has no PC row; `409` this server isn't the site's server (one in another server's site: the message names the machine to leave through) |

A `LauncherProduct` is `{product, name, version?, previous?, state, restarts, lastUpdate?,
waiting?}`:
`state` `running` / `stopped` / `starting` / `updating` / `rollingBack` / `failed` / `installed`
(an app the Launcher installs but doesn't run, Vesper Oriel: never `starting` or `failed`) /
`needsClose` (an app's update waits until the app is closed on its PC: Windows can't replace the
program of an app open in someone's session; `waiting` is `WaitingUpdate {to, since, later,
closing, asking}`: "Later" chosen there, "Close and update" under way, the app asking itself;
the update's action answers `result: waiting` with "Vesper Oriel is open on <PC>. Close it to
update." and records no outcome until it ran; updating it again asks on the PC again);
`previous` is
the kept version "Roll back" returns to; `lastUpdate` is an `UpdateOutcome {from?, to, result
(installed / rolledBack / failed), message, at}`. An update that doesn't come up healthy (its
`GET /api/v1/server` answering with the new version) within the Launcher's health timeout is
rolled back by the Launcher itself (`rolledBack`). `MachineHealth` is `{cpus, cpuPercent?,
memoryTotal?, memoryAvailable?, diskTotal?, diskFree?, gpus}`. Launchers are kept in memory
(they report again within 30 s of a restart); packages in `<data>/updates/packages/`.

**Releases from GitHub.** Vesper's releases are published on GitHub (one repository, a release line
per product told apart by the tag prefix `server-v`, `launcher-v`, `idn-node-v`, `oriel-v`; a
pre-release is a beta; each asset has its `.minisig` and the release a `manifest.json`;
`docs/PACKAGING.md`, "Releases"). The site's server checks them (default every 6 hours,
`ADC-Industries/Vesper`, stable; settings in `<data>/updates/github.json`): for each product and
platform the site has (the Launchers' reports, the server itself, what "Add app" asked for) the
newest release in the channel is downloaded with its signature and verified with the server's
update keys (the trusted comment must name the product, the release's version and the platform),
then added to the channel with `source: "github"` (the two newest such packages per product and
platform are kept). Failures back off from 5 minutes; a rate limit is waited out without asking
GitHub again; the error shows in `GithubReleases.error`. Installing stays an admin's action.

**Local control of updates** (Vesper Site Manager ▸ Devices, "Starting updates"; on by default). On, a
person at a PC may start updates from its Vesper Launcher (Update, Update everything, Go back, and
the Launcher's own "Install updates" setting: at night, as soon as found). Off, updates are
started only in Vesper Site Manager ▸ Devices: each Launcher hears it with the answer to its report
(`LauncherActions.localControl`, kept in its `site-updates.json` with the server that said it, so
a restart out of reach doesn't turn it back on), hides its Update buttons with one sentence
("Updates on this PC are managed by the site…"), shows its "Install updates" setting as managed
by the site and doesn't act on it, and its local API refuses an update or a rollback (`403
managedBySite`). Updates queued in Vesper Site Manager ▸ Devices always run, as does an admin's update the site's
server passes on to its own machine's Launcher (`/server-machine/actions`, marked with
`X-Vesper-Site-Action`, which a web page can't claim). A PC in no site is always under local
control. "Add app" isn't an update and is left as it is.

**The Launcher's own update** goes through its helper (`docs/LAUNCHER-PLAN.md`, Self-update).
While the helper installs the new version and restarts the Launcher, the Launcher reports its own
product `updating` (not `running` on the old version); a helper that never starts within two
minutes, or doesn't restart it in time (dpkg's lock wait, twice the health timeout and ten
minutes), is recorded as a `failed` `lastUpdate` saying why, and the update can be started again.
On Windows the helper's task is made from Task Scheduler XML that lets it start and keep running
on battery, and is run with `schtasks /Run /I`.

**Launcher keys (the join round).** A Launcher joins the site by pairing with the **site's server**
(`POST /api/v1/pair` with `"launcher": "<machineId>"`, `clientName` its machine's name; the server's
code pairs at once, without one it waits for an admin's approval like any pairing, listed in
`GET /api/v1/site/pairings` with `launcher: <machineId>` and named `Vesper Launcher – <name>`; a
machine of the site that isn't the site's server answers `409`; a `machineId` that isn't 1 to 64
of `A-Z a-z 0-9 - _ .` is `400`). What it gets is its machine's **Launcher key**: a named site API
key for the audience `app:vesper-launcher` (not `app:vesper`), scope `control`, bound at the site's
server to that machine ID (`site.json`). With it a Launcher reaches only `GET
/api/v1/updates/packages`, the package files and signatures, `PUT
/api/v1/updates/launchers/{its own machineId}` its `POST …/join-code` and `POST …/app-key/{app}` (the PC's key for an app, made or re-issued: `201 PairedKey`, the one before revoked); every other route answers `401`, and a report as
another machine `403`. A machine joining again gets a new key and its key from before is revoked.
Revoke one in Vesper Site Manager ▸ Security like any key; one still unused a day after it was made is revoked
as an Oriel pairing's is.

The Launcher's own local API (loopback only, `127.0.0.1:5556`; it refuses requests a browser makes
for a web page of another origin (an `Origin` or `Referer` other than its own
`http://127.0.0.1:5556`, `Sec-Fetch-Site` other than `none` or `same-origin`: `403`) and a
`POST`, `PUT` or `DELETE` without `Content-Type: application/json` or the package's
`X-Vesper-Signature` (`415`)) uses the same types:
`GET /launcher/v1/status` (`LauncherReport`), `POST /launcher/v1/actions` (`LauncherAction` →
`UpdateOutcome`; an update or install the channel can't serve comes from GitHub when the Launcher
checks it; an update or rollback `403 managedBySite` while the site manages the PC's updates), `GET /launcher/v1/catalogue` (`Catalogue`: what this machine can add, from the site's
channel and GitHub), `POST /launcher/v1/packages?file=NAME` (a package with `X-Vesper-Signature`),
`GET /launcher/v1/products/{product}/logs?lines=200` (text). For the tray window (`GET /`, the
Launcher's own page, same-origin) and the first-run wizard: `GET /launcher/v1/overview`
(`{status: LauncherReport, available: {product: version}, channel: {server?, lastReport?,
problem?}, setup, github: {direct, status: GithubReleases}, siteHere?: ErrorSite, light: ok|updating|attention,
localUpdates, programs: {product: path}, opened: {product: {at, problem?}}}`; `localUpdates`: a
person here may start updates (above); `programs`: the installed apps with a window (Oriel,
Transept, Cantor | Live) and their programs, which the tray app starts for the window's and the
flyout's **Open** (`/tray/do/launch?p=<product>`; the service, root or SYSTEM, can't open a window
in the person's session) and reports with `POST /launcher/v1/products/{product}/opened`
(`{problem?}`, programs only); `opened`: how each one's last Open went; `reopen`: apps closed for
their update ("Close and update") and updated, which the tray app opens again;
`siteHere`: the site this PC is in when the Vesper server on this PC runs it;
`github.direct`: no church server, the Launcher checks GitHub itself), `GET /launcher/v1/setup` (`{firstRun, roles,
availableRoles: [{id, name, available}], join: {state: notJoined (problem?) | waiting (server,
serverName, expiresInSeconds) | joined (server, serverName, keyId, joinedAt)}, machineName,
machineId}`), `PUT /launcher/v1/setup` (`{roles?, done?}`), `POST /launcher/v1/setup/join`
(`{server, code?}`: joins the site as above), `DELETE /launcher/v1/setup/join` (takes a waiting
join back, or leaves the site; `POST /launcher/v1/leave` leaves it too, answering what it did:
both `409 siteRunHere` with `site {siteName, serverName}` beside `error` on the PC whose own
server runs the site, which would join it again by itself), `POST /launcher/v1/products/{product}/start` and `…/stop` (body
`{}` → `204`). An app's update waiting until the app is closed: `GET
/launcher/v1/products/{product}/waiting` (`WaitingUpdate`; `404 notWaiting`) and `POST …/waiting`
(`WaitingAnswerBody {answer: asking | closeAndUpdate | later}` → `WaitingUpdate`; programs on the
PC and the Launcher's own page only; `409` none waits, or its update is under way): `asking`, said
every few seconds by Vesper Oriel while it shows the question itself, keeps the tray from asking
too; `closeAndUpdate` ends the app's programs if it is still open 20 s later, installs it and
lists it in `reopen`; `later` keeps it waiting without asking again. What the PC does (`docs/LAUNCHER-PLAN.md`, "Roles and products"):
`GET /launcher/v1/machine` (role, the roles offered, the products with their state, the site
choice, the change under way), `POST /launcher/v1/machine/review` (kept / installed / removed
before anything happens), `PUT /launcher/v1/machine` (`{role, products?, site?, source?, code?,
confirm?}`), `GET /launcher/v1/machine/run` with `…/retry` and `…/cancel`, `GET
/launcher/v1/machine/recommend`, `GET /launcher/v1/sites`; the overview carries `run` and the
setup `role` and `runState` too.

## Mosaic

The site's server manages the site's **display boxes** (Vesper Mosaic,
`docs/MOSAIC-DISPLAY-PLAN.md`; capability `mosaic`): machines of the site running Vesper Mosaic,
found through their machine's Launcher report (`mosaicDisplay`). Vesper sets each
screen's feed and settings through the box's API (`protocol::mosaic_box`) with site tokens for
`app:vesper-mosaic-display` pinned to the box's fingerprint, over the site's link (`vesper.mosaic`, see [Remote access](#remote-access)), and keeps them in
`<data>/machine/mosaic.json`; each box keeps its own as well (it keeps showing while the site's
server is down). A machine running a Vesper server is never a display box on a claim the box
hasn't confirmed (its screens are Vesper's own outputs, Configure Screens), and an address can't
be set for it (`409`). A server that isn't the site's server answers `managed: false` and `409`
for changes.

**A box away** (it didn't answer at its last read): a change for it (a feed, settings, a mode, a
wall, a channel's new source, its power) is kept and answers as done; its screens say
`waiting: true` (`MosaicScreen`) until a read finds the box again, and that round sends what was
kept. A box that answers and refuses a change is `503` (it is set again later). Instant things
(identify, a test pattern, a thumbnail) never wait: `503` while the box is away.

| Route | |
|---|---|
| `GET /api/v1/mosaic` | `MosaicState {managed, boxes: MosaicBox[], channels: MosaicChannel[], walls: MosaicWall[], routingProblem?, logo?: MosaicLogo {hash, width, height}, logoProblem?, machines?: MosaicMachine[] {machine, name, health}}` (`walls` absent from a server before walls; `machines`: the site's other machines with an IDN Node, neither boxes nor Vesper's: their Launcher's display box role makes them boxes) |
| `PUT /api/v1/mosaic/boxes/{machine}` | `PutMosaicBox {address?}` (admins): where a machine of the site is reached as a display box (an address, `host:port` or an `https://` URL; plain `http://` only to this machine; absent or empty: the addresses Vesper finds); it is listed once its Launcher reports its box → `MosaicState`; `404` not a machine of the site, `409` a Vesper machine or a removed one |
| `DELETE /api/v1/mosaic/boxes/{machine}` | (admins) forget its address and its screens' feeds and settings → `204` |
| `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/feed` | a `MosaicFeed` (operators): `{"kind":"none"}`, `{"kind":"source","source":"BOOTH (Program)"}` or `{"kind":"channel","channel":id}` → `MosaicState`; `404` no such box, screen (while the box answers) or channel; `409` the screen is a wall's tile (change the wall's feed); `503` kept, but the box answered and didn't take it now (Vesper sets it again); a box away: kept, waiting for it (above) |
| `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/settings` | `MosaicScreenSettings {fit (fit/fill/stretch), rotation (0/90/180/270), overscan (0–20 %), sound? {device, volumeDb (−60–12), mute}, fallback (logo/last/black), fallbackAfterSeconds (0–3600), tile?}` (admins; every field optional, defaults as listed first; `tile` is ignored: tiles come only from walls) → `MosaicState`; `400` out of range, `503` as above |
| `POST /api/v1/mosaic/boxes/{machine}/screens/{n}/identify` | `MosaicIdentify {seconds? (0.5–600, 5)}` (operators): the screen shows its number and name → `204` |
| `POST /api/v1/mosaic/boxes/{machine}/screens/{n}/test-pattern` | `MosaicTestPattern {on, seconds? (1–3600)}` (operators) → `204` |
| `POST /api/v1/mosaic/boxes/{machine}/identify`, `…/test-pattern` | the same for every screen of one box (operators) → `204` |
| `GET /api/v1/mosaic/boxes/{machine}/screens/{n}/thumbnail?w=480` | a JPEG of what it shows; `404` it shows nothing, `503` the box doesn't answer |
| `POST /api/v1/mosaic/identify`, `/api/v1/mosaic/test-pattern` | the same for every screen of every box → `204`; `503` names the boxes that didn't take it |
| `GET /api/v1/mosaic/channels` | `MosaicChannel[] {id, name, source, screens, router?}` (`screens`: how many follow it; `router`: the IDN router carrying it on the site's server, `HOST (Channel Main)`) |
| `POST /api/v1/mosaic/channels` | `PutMosaicChannel {name, source?}` (admins) → `201 MosaicChannel`; `409` the name is taken (case-insensitive) |
| `PUT /api/v1/mosaic/channels/{id}` | `PutMosaicChannel {name?, source?}` (a new name: admins; only the source: operators): every screen following it shows the new source (on its router: one `routers.route` on the site server's Node) → `MosaicState`; `503` names the screens (or the router) that didn't take it now |
| `DELETE /api/v1/mosaic/channels/{id}` | (admins) → `204`; `409` while screens or a wall follow it |
| `POST /api/v1/mosaic/walls` | `PutMosaicWall {name (1–48 characters, unique; `wall:` and the name at most 64 bytes), rows, columns (1–16), bezelMm: [h, v] (0–10000), screenMm?: [w, h] (needed with a bezel), feed?, cells?: MosaicWallCell[] {row, column (from 0), machine, screen}}` (admins) → `201 MosaicWall`; `400` a rule broken (a cell outside the grid or holding two screens, a screen in two cells), `404` no such box, screen or channel (for a screen new in the wall: one in it already stays while its box is gone or doesn't list it now), `409` the name is taken, a screen is in another wall, a Vesper machine; `503` made, but not every screen took it now |
| `PUT /api/v1/mosaic/walls/{id}` | `PutMosaicWall`, the wall whole (admins): moved screens get their new tile, screens taken out lose theirs and keep showing the feed → `MosaicState`; errors as above |
| `PUT /api/v1/mosaic/walls/{id}/feed` | a `MosaicFeed` (operators): every tile → `MosaicState`; `503` names the screens that didn't take it now |
| `POST /api/v1/mosaic/walls/{id}/identify` | `MosaicIdentify` (operators): every tile's screen → `204` |
| `DELETE /api/v1/mosaic/walls/{id}` | (admins): its screens lose their tiles and keep showing the feed → `204` |
| `GET /api/v1/mosaic/logo` | the site's logo (PNG) for the boxes' fallback; `404` none |
| `PUT /api/v1/mosaic/logo` | a PNG or JPEG body (admins; ≤ 8 MB, ≤ 7680 × 4320; kept as PNG) → `MosaicState`; `400` not a picture. Put on every box online in the site that keeps media (`PUT media/logo.png` on the box, after `GET media` says it hasn't that file): a screen whose fallback is the logo shows the new one as soon as it is whole. `MosaicBox.logoState`: `onBox` (the box has it), `failed` (refused: `MosaicState.logoProblem`; tried again a minute later), `notKept` (the box's version keeps no media: not sent, a note) |
| `DELETE /api/v1/mosaic/logo` | (admins) no logo pushed any more (the boxes keep theirs) → `204` |

A `MosaicBox` is `{machine (fingerprint), name, health (as in Vesper Site Manager ▸ Devices), address?,
logoState? (`onBox`/`failed`/`notKept`), addressFrom? (`admin`: set with `PUT …/boxes/{machine}`,
it overrides the others; `site`: where the box's embedded Node reports, or the Site Manager sees
it; `join`: where it asked to join from; `launcher`: where its Launcher reported from), reachable,
problem?, screens: MosaicScreen[], version? (its Vesper Mosaic's), launcherMachine? (its
Launcher's machine ID: the box is kept by it as well, so a re-joined box keeps its screens and
walls), updateNeeded? ("update this box": what Vesper wants of it that its version can't do, not
sent), note?}`. A box's `MosaicScreen` also has connected?, modes?, mode? (the one Vesper set,
else the box's own), currentMode?; `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/mode`
`PutMosaicMode {mode: DisplayMode | null}` (admins; `null`: the display's preferred mode) →
`MosaicState`, `400` a mode the display doesn't offer. Its `slideshow?` is `MosaicSlideshow {on, mark,
channel? (the signage channel its feed shows), supported (the box keeps slideshows), images, bytes, pushedAt?,
playing?, problem?}`: the fallback slideshow the site's server renders from that channel's playlist and puts on
the box, played when the feed is lost beyond the hold, with a small "offline" mark in the screen's corner unless
`mark` is off; `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/slideshow`
`PutMosaicSlideshow {on, mark?}` (admins; `mark` absent: as it was) → `MosaicState`. A box is reached over HTTPS accepting only
that machine's own site certificate (IDN's `lan_client_config`), at any address. A machine runs a
Vesper server when it is a Vesper box of the site, or the IDN Node a Vesper server reports as its
own machine's (each server reads its Node's fingerprint and sends it over the Codex link's
presence report, `node`). A `MosaicScreen` is `{number (from 1), name (the display's model, else
its connector), width?, height?, feed (what Vesper has it show;
`none` also while Vesper never set it: the box keeps its own feed, and changing only the screen's
settings doesn't touch it), showing (the feed the box has now), testPattern?, settings (Vesper's,
or the box's own as it last reported them while Vesper never set them, so that a change starts
from them), status, problem?}` with `status`
`showing`, `connecting`, `lost` (the feed went; the last picture holds), `fallback`, `idle` (no
feed), `offline` (the box doesn't answer or is offline in the site) or `error` (`problem`). A
`MosaicTile {rows, columns, row, column, bezelMm: [h, v], screenMm?: [w, h], group?}` places a
screen in a video wall; a screen of a wall also has `wall` (the wall's id) and, while it shows a
picture, `sync` (`MosaicSync {group, mode, delayMs, late, lateRecently}`: IDN's frame sync, late
pictures counted by the box and since the read before).

**Channels are IDN routers** on the site's server's own IDN Node (`routers.list`, `Channel
<name>=SOURCE; …`, applied through the Site Manager it hosts): screens and walls following a
channel are given the router's source (`MosaicChannel.router`), and a channel's new source is one
`routers.route` there (the screens hold their picture and cut to the new one; the Node keeps it
in its saved list). Sending `routers.list` puts every router back to the sources in it, so the
list always carries each channel's current source; at its start the server doesn't send it when
the Node's report already shows the same list. Without an IDN Node
on the site's server, or while its Node refuses the list (`MosaicState.routingProblem`), each
screen is given the channel's source itself, as before; existing channels move onto routers by
themselves once the list is taken.

A **video wall** (`MosaicWall {id, name, rows, columns, bezelMm, screenMm?, feed, cells, status,
synced, problem?, delayMs?, lateRecently}`) shows one picture across its screens, of one box or
several: every tile gets the same geometry with its own row and column, the sync group
`wall:<name>` and the wall's feed (settings before the feed). `status` is its tiles' worst;
`synced` is true while every tile showing a picture is in the wall's group and none dropped late
pictures lately; `problem` says what is wrong, for people. A wall of this server's own displays is
Configure Screens' Grouped / Edge Blend, not Mosaic. The state is read from every box every 5 s
(feeds, and settings the box lost, are set again; settings a box didn't take when they changed,
a tile leaving included, are sent until it does); a change is announced with `siteChanged`
(`mosaic`).

## Signage

The site's server renders the site's **signage** (`docs/SIGNAGE-PLAN.md`; capability `signage`).
Each **channel** is a screen of that server (kind `{"type":"signage","channel":id}`, named
`Signage: <name>`; not an operator screen) with an IDN output whose source name is the channel's
name, so receivers list it as `HOST (Lobby)` (`source`) and Mosaic screens, walls and channels
follow it like any other source. A channel's **schedule** (`SignageSlot {id, playlist, days (0 =
Monday … 6 = Sunday; empty: every day), start, end (minutes; an end at or before the start runs
past midnight), from?, until? (YYYY-MM-DD, inclusive), priority}`) picks its playlist: the highest
priority of the slots playing now, a tie going to the one listed first, else the channel's
`defaultPlaylist`. A **playlist**'s items (`SignageItem {id, content, duration (1–3600 s),
transition?}`, a 1 s dissolve by default) play in turn in the layout's main zone; `content` is
`{"kind":"slide","presentation":id,"slide":n}` (from 0), `{"kind":"image","asset":id}`,
`{"kind":"video","asset":id,"sound"?:true}` (looping; muted unless `sound`, which plays its
soundtrack on the server's audio with the media layer's level and mute, one player synced with
the picture, fading with the item's transition), `{"kind":"text","title","body"}`,
`{"kind":"feed","feed":id,"rows":1–8}` or `{"kind":"weather"}` (the built-in weather slide: the
place, the weather now with its icon, today's high and low, the next three days and the credit;
skipped while there is no weather). An item that can't be shown (a missing presentation,
slide or media file, a feed with no rows) is skipped and named in the channel's `now.problem`.
**Layouts:** `full`, `mainTicker`, `mainSidebar`, `mainSidebarTicker`; the sidebar shows the
clock, the countdown to the next of the settings' `services` and the weather (with its credit),
the ticker scrolls `ticker` then the titles of `tickerFeed`'s rows. **Feeds** are read with IDN's
`idn-feeds` every `refresh` seconds (60–86400): `url` is an `http(s)://` address (a Google Sheet's
link is read as its CSV export) or a file on the server, `format` `auto`/`csv`/`tsv`/`json`/`xml`
(RSS too); a failed read keeps the last good rows (`problem` says why). The **weather** is
Open-Meteo's for `settings.place` (while `settings.weather` is on), read every 30 minutes (5
minutes after a failed read, which keeps the last good forecast) and left out once older than 6
hours; `weatherStatus {readAt?, triedAt?, problem?}` says how its reads go. A server reads it
only when started with Open-Meteo's addresses (the `vesper` binary; never in tests).
**Weather tokens:** a slide or announcement played on a channel has `{weather.place}`,
`{weather.temp}`, `{weather.text}`, `{weather.high}`, `{weather.low}`, `{weather.rain}`,
`{weather.icon}`, `{weather.unit}`, `{weather.credit}`, `{weather.updated}` and
`{weather.tomorrow.day|text|high|low|rain|icon|date}` replaced in its text as it is drawn
(temperatures in whole degrees, "47°"; `{weather.unit}` is `F` or `C`; empty while there is no
weather); a text box holding only `{weather.icon}` or `{weather.tomorrow.icon}` draws the icon
(`clear`, `clear-night`, `partly-cloudy`, `partly-cloudy-night`, `cloudy`, `fog`, `drizzle`,
`rain`, `freezing-rain`, `snow`, `thunderstorm`) in its place, and a slide that used a token gets
the credit along its bottom edge. `SignageWeather {temperature, high, low, summary, code, icon,
days: [{date, code, summary, icon, high, low, precipitation?}], readAt, credit}`: today first.
Kept in `<data>/machine/signage.json` and `signage-cache.json`; a server that isn't the site's
server answers `managed: false` and `409` for changes. Changes are announced with `siteChanged`
(`signage`) and audited.

| Route | |
|---|---|
| `GET /api/v1/signage` | `SignageState {managed, channels: SignageChannel[], playlists, feeds, settings, weather?, weatherStatus, override?}`; each channel has `now: SignageNow {playlist?, slot?, item?, next?, health (ok/idle/problem), problem?, overridden}` |
| `POST /api/v1/signage/channels` | `PutSignageChannel {name, layout?, defaultPlaylist?, slots?, ticker?, tickerFeed?}` (admins) → `201 SignageChannel` (its screen and output made); `409` the name is taken (case-insensitive) |
| `PUT /api/v1/signage/channels/{id}` | `PutSignageChannel` (admins; only fields sent change, `""` clears `defaultPlaylist`/`tickerFeed`, `slots` whole) → `SignageChannel`; a new name renames its screen and output, and Mosaic's channels, walls and screens showing the old source name show the new one |
| `DELETE /api/v1/signage/channels/{id}` | (admins) → `204`; its screen and output go; `409` while a Mosaic channel, wall or screen shows its source |
| `POST /api/v1/signage/playlists`, `PUT …/{id}` | `SignagePlaylist {name, items}` whole (admins) → `201`/`200 SignagePlaylist` |
| `DELETE /api/v1/signage/playlists/{id}` | (admins) → `204`; `409` while a channel plays it |
| `POST /api/v1/signage/feeds`, `PUT …/{id}` | `SignageFeed {name, url, format?, refresh?, mapping? {title, body, when}}` (admins) → `201`/`200 SignageFeed`; read at the next tick. `url` is an `http(s)://` address (never this machine's, nor any link-local address, read as communication actions read it; each read connects only to addresses that are neither, every connection checked, redirects included, against the addresses of the one name lookup it uses: IDN's `read_table_with` with an address check) or a file in the server's `<data>/signage-feeds/` folder (its name there, e.g. `events.csv`); anything else is `400` |
| `DELETE /api/v1/signage/feeds/{id}` | (admins) → `204`; `409` while an item or a ticker uses it |
| `POST /api/v1/signage/feeds/preview` | a `SignageFeed` (admins): read once → `SignageFeedPreview {columns, rows}` (20 rows); `400` it can't be read |
| `PUT /api/v1/signage/settings` | `SignageSettings {weather (on unless `false`), place? {name, latitude, longitude}, fahrenheit (°F unless `false`: the temperature unit, only what this setting says), services: [{day, minute, name}]}` (admins) → `SignageSettings`; a new place or unit, or the weather switched on, reads it again at once |
| `GET /api/v1/signage/places?q=Springfield` | Open-Meteo's geocoding (admins) → `SignagePlaces {places}`; `503` it can't be reached |
| `POST /api/v1/signage/override` | `SignageOverride {text (1–500), style (urgent/info), channels (empty: all), seconds?}` (operators): over everything on its channels at once → `SignageOverride` with `since`, `until?` |
| `DELETE /api/v1/signage/override` | (operators) → `204` |

## Scripture

Bible translations stored on the server (`*.vbible` files: the bundled folder, `--scripture-dir`, and the data folder's `scripture/`), so the Bible works offline. Capability `scripture`. A translation is named by its `id` (`KJV`, case-insensitive). References are typed the way people write them: `Jn 3:16-18`, `1 Cor 13`, `Psalm 23:1–4, 6`, `John 3:35–36, 4:1–2` (after a comma a bare number is a verse of the chapter before it, `C:V` starts another chapter, `;` always starts a chapter context), `Gen 1:31-2:3`, `Jude 3`; English book names and the usual abbreviations, and (batch 9) the book names of the translation's `language` (tables for `es`, `pt`, `fr`, `de`; accents optional: "Genesis" finds "Génesis"). A translation whose file names its books in English (or not at all) shows them in its language where there is a table (`books`, `bookName`, labels: "Juan 3:16", "Salmo 23"); names the file gives in its language are kept. Labels come back normalised with en dashes ("Psalm 23:1–4, 6", "John 3:35–36; 4:1–2", "1 Corinthians 13").

| Route | |
|---|---|
| `GET /scripture/translations` | `ScriptureTranslation[]`: id, abbreviation, name, language, licence, `attribution` (a line generated slides must carry, when the translation has one), `origin` (`bundled` / `local` / `online`), number of books; online translations (YouVersion, "Online Bibles" below) come last |
| `GET /scripture/translations/{id}/books` | `ScriptureBook[]`: USFM `key`, `name`, `testament` (`old` / `new` / `other`), `chapters` (verse count of each) |
| `GET /scripture/parse?translation=&q=` | `ScriptureParse`: `ok`, `book` / `bookName` once a book is recognised, `ranges` (`VerseRange`: chapter, verse, endChapter, endVerse), `label`, or `error` ("John 3 has 36 verses"): live feedback for a reference box |
| `GET /scripture/passage?translation=&ref=` | `ScripturePassage`: `label`, `ranges`, `attribution`, `verses` (`ScriptureVerse`: book, chapter, verse, text; verses the translation lacks are left out). `400` with the reason for a bad reference, `404` for an unknown translation |
| `GET /scripture/search?translation=&q=&limit=` | `ScriptureSearch`: verses holding every word of `q` (case-insensitive), canonical order, at most `limit` (default 50, at most 500), and `total`; an online translation: YouVersion's search, in its order (relevance), at most 20 hits |
| `POST /scripture/slides` | `ScriptureSlideRequest` → `ScriptureSlides`: the presentation's `name` and each slide's `text`, `reference` and `attribution`; nothing is written |
| `GET /scripture/preview?translation=&reference=&theme=&template=&versesPerSlide=&maxChars=&verseNumbers=&referenceOn=&secondTranslation=&secondLayout=&slide=&w=` | PNG (`w` default 320) of generated slide `slide` (0-based) with the theme, as it would be stored (a parallel passage as its layout shows both translations) |
| `POST /scripture/presentations` | `ScriptureCreate` → `201 ScriptureCreated` (`presentation`, `name`, `slideCount`, `playlistItem`) |
| `POST /scripture/presentations/{id}/resplit` | `ScriptureResplit {force?}` → `ScriptureResplitResult {presentation, slideCount, changed}`: the passage split again with its theme as it is now; `409` when the operator edited it and `force` isn't set (or it changed while it was being split), `423 locked` when another client holds its edit lock (the writer is `X-Client-Id`), `400` for a presentation not made on the Bible page |

**Online Bibles (YouVersion)** (stage 5): the Bibles the server's YouVersion Platform app key is licensed for are translations too, `origin: online`, IDs `yv-<YouVersion Bible id>` (`yv-3034`), the Bible's copyright notice as `attribution` (so it is on the last generated slide like a built-in translation's credit). They work like the others in every route above (books, parse, passage, search, slides, previews, presentations, parallel passages); their lookups wait for YouVersion. Passages are fetched through YouVersion's passages endpoint, one request per chapter of a reference (YouVersion's ranges don't cross chapters), and kept in memory while the server runs; nothing is stored on disk (pending YouVersion's terms). Failures answer with an operator-facing `message`: `503 unavailable` for no key ("isn't configured in this build"), the key refused (YouVersion's 401), a Bible not licensed to the key (its 403), YouVersion unreachable ("can't reach YouVersion … the built-in translations keep working"); `429 rateLimited` when YouVersion limits the key ("try again in N s"; nothing is sent to YouVersion until its `Retry-After` has passed); `404` for a Bible it doesn't have. The translations list leaves YouVersion's out when it can't list them (the status says why).

| Route | |
|---|---|
| `GET /scripture/providers/youversion?refresh=` | `YouVersionStatus`: `key` (`builtIn`: the key compiled into this build; `church`: the church's own key saved on this box, which overrides it; `none`), `builtIn` (this build has a key), `bibles` (the key's Bibles as `ScriptureTranslation`s, as last listed; `refresh=true` lists them again now: only for admins and the server machine, others get the list as it is; at most once in 30 seconds, YouVersion's key being shared), `listedAt`, `lastError` / `lastErrorAt` (the last failure talking to YouVersion), `cachedVerses`, `persistentCache` (`false`). The key is never in it |
| `PUT /scripture/providers/youversion` | `YouVersionKey {key?}` → `YouVersionStatus`: saves the church's own app key on this box (`<data>/machine/scripture.json`, owner-only, write-only: no route returns it), or removes it (`key` absent, `null` or `""`: the built-in key again). Admins (`403` otherwise; the server machine itself always). Audited (`scripture.youversionKey`: set, cleared or refused, never the key). A key is one word of at most 256 characters (`400`). Forgets what was fetched with the old key and lists the Bibles again |

**Slides** (`ScriptureSlideRequest`): `translation`, `reference`; `theme` (+ `template`; default the theme's template slide named like "Scripture", else its first) styles every slide by applying the template (copy semantics, the theme isn't changed), else a plain layout (white on black); slides are split **by measuring**: each candidate slide is built as it will be stored (the theme applied, its reference and attribution lines) and its text laid out with the renderer's text layout in its box at the authored size (font, size, box, margins, line spacing; a shrink-to-fit box is measured unshrunk), and a slide takes as many whole verses as fit, at most `versesPerSlide` when given, at most `maxChars` characters when given (60–2000); a verse that doesn't fit a slide on its own breaks between words (the longest start that fits) and continues on the next slide, where following verses may join it: the broken part ends with ` …`, the continuation starts with `… `, the verse number is on the first part only, and both slides' references name the verse (a box too small for even one word, e.g. a one-line box that must also hold the reference, gets one word a slide and a warning in the log); `verseNumbers` (superscript); `referenceOn` `each` (default) / `last` / `none`: the reference line names the verses on that slide and the translation ("John 3:16–17 KJV"); the translation's attribution line, if any, is on the last slide. Each slide has a text element (placeholder slot `text1`) and a reference element (slot `reference`); a theme without a `reference` slot gets the reference appended to its last text slot.

**Parallel Bible** (batch 16): `secondTranslation` (a translation ID; `404` when unknown, `400` when it lacks the book) adds the same verses in that translation to every slide as its second language (`Slide.translation` on the `text1` element, see [Dual-language slides](#dual-language)), verse-aligned by chapter and verse (verses only the second has are left out; a verse the primary breaks across slides is broken in the second in proportion of words), with `secondLayout` as the slide's preferred layout (`sideBySide` by default; `stacked`, `second`, `primary`). The primary decides the split; the fits check lays each slide out as that layout draws it (in the theme's `secondLanguage` style), so both texts fit. The reference line names both translations ("John 3:16–17 KJV · RVR"), the attribution line both notices, the default name "John 3:16–17 (KJV · RVR)"; `ScriptureSlides` gives each slide's `second` text; `scripture.generated` records `secondTranslation` and `secondLayout`, so splitting again keeps them. The preview route takes `secondTranslation=&secondLayout=` too.

**Presentations** (`ScriptureCreate` = the slide request + `then`, `playlist`, `name`): a presentation with `scripture` set (so its summary's `kind` is `scripture`), category `Scripture`, named by the label and abbreviation ("John 3:16–18 (KJV)") unless `name` is given, in the active collection's library named **Scripture** (created when missing), with `templateOrigin` naming the theme. `then`: `none`, `playlist` (appended to `playlist`; `400` without one, `404` for an unknown one) or `show` (its first slide goes live at once, no playlist). Nothing is written when the request is refused. On a show box the writes go to the site's Codex like other content writes, as the client that asked.

**Split again when the theme changes** (batch 9): a created passage records its request in `scripture.generated` (`ScriptureGenerated`: `translation`, `reference`, `theme`, `template`, `versesPerSlide`, `maxChars`, `verseNumbers`, `referenceOn`, `secondTranslation`, `secondLayout`, `slides`: a digest of the sections as generated, `stale`). After an edit of a theme, the server (the Codex box) splits again, in the background and a moment later, every passage made with that theme whose sections still match the digest, in the collection the theme edit changed (a show box's edit: the collection it shows): one presentation edit replacing its slides (so undo brings the old split back; a slide that still starts at the same verse keeps its ID, so a live passage keeps its place), applied only to the revision it was split from, `documentChanged` as for any edit. A passage the operator edited, one someone holds the edit lock on, or one that changed while it was being split keeps its slides and gets `stale: true`; `resplit` with `force` splits it again (the edits are replaced). Passages made before batch 9 have no `generated` and stay as they are.

## Recording and streaming

Capability `streaming` (`docs/RECORD-STREAM-PLAN.md`). A screen's picture and the program audio
are recorded to a file on the server and streamed to RTMP(S) and SRT targets through IDN's
gateway (one hardware encode per job; the CPU's H.264 where the box has no GPU encoder). They run
in the server's `switcher` program, with or without Transept: they go on while the screens' program
starts again (the last picture, silence); after a crash of their own they start again by
themselves, a recording in a second file, with a notice (`screensAgain`). While that program is
away the status is empty and everything else here answers `503`.

Starting, stopping, splitting and removing a target need the operator role (`403` without it) and
are written in the site's audit, refusals too: `screen.recording.start`, `.stop`, `.split`,
`screen.stream.start`, `.stop`, `screen.stream.target.remove`. The settings, the targets and the
status need a paired client only. A cue's Record / Stream action needs no role of whoever runs it.

| Route | |
|---|---|
| `GET /api/v1/streaming` | `StreamingSettings`: `recording` (`RecordingSettings`), `targets` (`StreamTarget[]`, keys never included: `hasKey`), `recordingsFolder` (where files go now), `encoders` (`{codec, label}[]`: what this box encodes; empty = it can't record or stream) |
| `PUT /api/v1/streaming/recording` | `RecordingSettings` → `StreamingSettings`: `screen` (`null` = the first enabled screen), `container` `mp4` (fragmented, default) / `mkv`, `codec` `h264` / `hevc` / `av1`, `videoMbps` 0.5–100 (12), `audioKbps` 64–512 (192), `splitMinutes` 0–1440 (0 = one file), `folder` (absolute, `null` = the data folder's `recordings`), `minFreeGb` (2); `400` for values outside these |
| `POST /api/v1/streaming/targets` | `StreamTarget` → the target with its `id`: `name` 1–64 characters, `kind` `rtmp` (`url` `rtmp://` or `rtmps://` without the key, `key` the stream key) or `srt` (`url` `srt://host:port?…`, passphrase and stream ID in the query; a `key` sent with an SRT target is not kept), `screen`, `codec`, `videoMbps` 0.5–50 (6), `audioKbps` 64–320 (160); at most 16 targets |
| `PUT /api/v1/streaming/targets/{id}` | the whole target; `key` absent keeps the saved key while the server (scheme, host and port) stays the same (and the kind: RTMP and SRT are different servers); for another server an RTMP target with a saved key needs `key` (`400` without it: enter the key again, or `""` to save the target without one), `""` clears it; an SRT URL is shown with its query values as `***`, and values sent back as `***` keep the saved ones on the same server (`400` for another server: enter them again). A running stream keeps its old settings until restarted |
| `DELETE /api/v1/streaming/targets/{id}` | `204` (a running stream is stopped first) |
| `POST /api/v1/streaming/targets/{id}/start`, `…/stop` | optional `{screen}` → `StreamingStatus`; `409` when already running / not running or no encoder takes the codec, `400` for an RTMP target without a key |
| `POST /api/v1/recording/start` | optional `{screen}` → `StreamingStatus`; `409` when already recording, `507 insufficientStorage` under `minFreeGb` free in the folder |
| `POST /api/v1/recording/stop` | the file is finished (trailer written) before the answer; `409` when not recording |
| `POST /api/v1/recording/split` | closes the file and goes on in a new one (`part` + 1) |
| `GET /api/v1/streaming/status` | `StreamingStatus`: `recording` (`screen`, `screenName`, `file`, `state`, `detail`, `startedAt` ms, `seconds`, `bytes`, `part`, `videoKbps`, `skippedPictures`, `dropped`, `freeBytes`) or `null`, and `streams` (per running target: `state`, `detail`, `seconds`, `bytes`, `sentKbps`, `videoKbps`, `reconnects`, `dropped`, `skippedPictures`, `lagMs`) |

`state` is `connecting`, `live`, `retrying` (a stream that can't connect keeps trying; `detail`
says why) or `failed` (a recording that couldn't be written). Files are named after the screen and
the start time (`Audience 2026-11-25 14-03-07.mp4`); `splitMinutes` parts get `-2`, `-3`, ….
A running recording stops itself, with a warning notice, when the folder's disk falls under half of
`minFreeGb`. There is no WebSocket message yet: clients poll the status (Oriel every 2 s). Stream
keys and SRT URLs stay in the box's `machine/streaming.json` (owner-only on Unix), are never
logged, never sent back and never part of settings backups.

## Media preparation

On the Codex box (`docs/MEDIA-PREP-PLAN.md`). After an upload is probed, a background job
analyses a video or sound file (EBU R128 loudness, the gain to the house target, a poster frame
that isn't black) and converts a video that is hard to play live to the house format (H.264 or
HEVC 8-bit 4:2:0, constant frame rate, AAC 48 kHz stereo, MP4); the asset then plays the copy
and keeps its original. What it found is the asset's `prep` (`MediaPrep`): `trimIn`/`trimOut`
(the operator's, non-destructive: a use that sets its own in or out point keeps its whole range), `loudness` (LUFS), `peak`
(dBFS), `gainDb` (added to a use's level at playback, never baked in), `posterAt`, `original`
(`PreparedOriginal {location, probe, reasons, format}`), `analysed` (the SHA-256 of the file
prepared: each file once), `notes`, `error`, `at`. A relink forgets all but the trim.

| Route | |
|---|---|
| `GET /api/v1/codex/media-prep` | `MediaPrepStatus`: `settings`, `jobs` (`MediaPrepJob {asset, collection, name, step, progress, error?}`; `step` `queued`, `analysing`, `converting`, `waitingForLive`, `done` (listed a minute), `failed`), `converter` (IDN's converter and the FFmpeg it runs on, `IDN media conversion, FFmpeg 8.0.1 (…)`; absent: videos are analysed, not converted), `encoder` (the encoder a conversion would use now with the settings, for people: `VA-API`, `NVENC`, `OpenH264 (CPU)`; absent: none, media aren't converted), `gpuEncoder` / `cpuEncoder` (what this box has for the house codec; absent: none), `codecEncoders` (`{h264, hevc}`, each `{gpu?, cpu?}`: what this box has for either codec, for a codec chosen but not saved yet; absent from older servers), `live` |
| `PUT /api/v1/codex/media-prep` | `MediaPrepSettings` (admins) → the saved settings: `enabled` (new uploads, default on), `transcode` (on), `video` `h264` / `hevc`, `loudnessTarget` −30…−5 (−16), `maxJobs` 1–4 (1), `whileLive` `lowPriority` (default: conversions go on at the lowest priority while something is live on the box) / `wait` (they stop and start again once nothing is live), `priority` `low` (default) / `normal` (while nothing is live), `quality` `standard` (default; IDN's bit rate by size and rate × 1.6: 12 Mb/s at 1080p30 H.264) / `high` (× 2.67) / `maximum` (× 4), `videoKbps` (optional: an explicit bit rate, 1 000–60 000), `maxSize` `keep` (default) / `1080p` / `2160p`, `encoder` `auto` (default: the GPU's where there is one, the CPU's while live) / `gpu` / `cpu`. Fields left out take their defaults (settings saved before load so) |
| `POST /api/v1/codex/collections/{id}/media/{asset}/prepare` | optional `PrepareMedia {again}` → `202`; `400` for a picture |
| `PUT /api/v1/codex/collections/{id}/media/{asset}/trim` | `SetMediaTrim {trimIn?, trimOut?}` (seconds; absent = none) → `RelinkedAsset`; `400` for a negative time, one past the end, or an out point not after the in point |
| `POST /api/v1/codex/collections/{id}/media/{asset}/original` | the asset plays its original again (not converted again by itself) → `RelinkedAsset`; `409` when it plays its original already |

On a show box, `…/media-prep` answers `409 codexElsewhere`; `prepare`, `trim` and `original` are
forwarded to the Codex box; a show box plays a prepared asset's original while its copy is still
copying to it. Jobs not finished survive a restart. There is no WebSocket message for jobs: clients poll the status
(Oriel every 2 s while jobs are open); asset changes arrive as `documentChanged` as usual.

### Preview copies

IDN's media library on the Codex box makes a small copy of each video (H.264 + AAC in MP4, at
most `height` lines, about `kbps`; none for a video already that small, for pictures or for
sound), so Oriel and the site's other machines can look at a video without its original.
Outputs always play the original. IDN's media worker makes them (`idn-codec` in IDN's
programs folder: `--idn-programs`, the package's `/usr/lib/vesper/idn/bin`, else beside `vesper`;
a server without it does the work in a process of its own program).

| Route | |
|---|---|
| `GET /api/v1/codex/previews` | `PreviewCopies {on, height, kbps, maker, error?, copies, bytes}`: the setting "Make preview copies" (the library's own; IDN's default on), the copies' lines and bit rate, the maker (`working`, `off`, `waiting` with `error` saying why), the copies on disk; `503` while the library isn't open. Also `CodexStatus.mediaLibrary.previews` on the Codex box |
| `PUT /api/v1/codex/previews` | `UpdatePreviewCopies {on}` (admins, audited `codex.previewCopies`) → `PreviewCopies`; `codexChanged {parts: ["status"]}` |
| `GET`, `HEAD /api/v1/codex/library/{id}/preview` | library item `id`'s preview copy (`video/mp4`): `206` with `Content-Range`, at most 8 MiB an answer (from the start when no `Range` is sent), `416` for a range past its end, `404` while it has none (yet); a `HEAD` says its whole length (`Content-Length`) and `Accept-Ranges: bytes` |

On a show box, `…/previews` answers `409 codexElsewhere`; `…/library/{id}/preview` is answered
by the box itself with a copy fetched from the Codex's library at the first `GET` (`404` for a
copy over 512 MB; `503` while another request's fetch of it is under way), kept in
`codex-cache/previews/` (at most 2 GB, the oldest go first). A `HEAD` fetches nothing: before
the copy is fetched it answers `200` with the length the Codex's library gives. While the Codex
can't be reached a copy fetched before still plays; without one the answer is `503`.

## Reports

`GET /api/v1/reports/ccli?from=YYYY-MM-DD&to=YYYY-MM-DD` → `CcliReport {from, to, rows, uses}`
(both days included; default the last 6 months). Each time a song (a presentation with song
metadata: a CCLI number, title or authors) goes live, the box logs one `CcliUse` per service
(the playlist it was shown from, else the day): `date`, `at`, `service`, `presentation`, `title`,
`ccliNumber`, `authors`, `projected` (an audience screen was on), `streamed`, `recorded` (at the
time it went live, or later in the same use). `rows` (`CcliReportRow`) count the uses per song,
most used first. `GET /api/v1/reports/ccli.csv?from=&to=` gives the rows as CSV with the columns
CCLI's reporting asks for (`Song Title`, `CCLI Song #`, `Authors`, `Times Used`, `Projected`,
`Streamed`, `Recorded`, `From`, `To`). Reporting itself is done on CCLI's site. The log is per box
(`reports/ccli-usage.jsonl` in its data folder).

**Settings ▸ CCLI.** `GET /api/v1/settings/ccli` → `CcliLicenseStatus {settings: CcliLicense
{licenseNumber?, enabled, showOn}, importedLicense?}`: the show settings' `ccli` licence number
(verbatim, trimmed), the copyright line on or off, and on which of a song's slides
(`firstSlide`, `lastSlide`, `firstAndLast`, `allSlides`, counted in its play order).
`importedLicense` is the licence number the SongSelect files read last carried (`CCLI License #`,
kept in `reports/ccli-imported-license.txt`): clients offer it while no number is set. `PUT
/api/v1/settings/ccli` (`CcliLicense`; the site's admins, `403` otherwise) saves the three and
answers the same; the line's `layout` and `template` stay as they are, every screen draws the new
line at once, and a `documentChanged` (`showSettings`) goes out. `400` a number over 40
characters or with a line break, or an unknown `showOn`. The settings are the box's own (a show
box answers for itself).

## Check Ready

<a id="ready-check"></a>Capability `readyCheck`; any paired client. `POST /playlists/{id}/ready-check`
(no body) says what would go wrong with a playlist in a service (`400` for a folder, `404` when
there is no such playlist): `ReadyCheck {playlist, name, checkedAt, findings: [{area, severity,
text, item?, place?}]}`. `text` is one plain sentence in English; `severity` is `problem`
(something won't show or play), `warning` (worth a look) or `ok`, and the findings come in that
order. `item` is the playlist's item a finding is about (the first of several), `place` where it is
put right: `screens`, `videoInputs`, `displays`, `storage`, `backups` or `cloudBackup`.

| `area` | What is looked at |
|---|---|
| `items` | presentations no longer in the library, placeholders, items this version can't show; an empty playlist |
| `media` | files that can't be found (`problem`) and files still being copied here (`warning`; the check asks for them first, as `POST …/media/first`) |
| `fonts` | fonts this server or a show box lacks (`GET /fonts/missing`) |
| `inputs` | the video inputs and network sources the items show (video input items, slides' actions with the macros they run, camera boxes): deleted, no source chosen, or not on the network. A source given by its address can't be looked up: a `warning` |
| `outputs` | outputs of this server's screens that don't run (signage screens': a `warning`) |
| `displays` | on the site's server: display boxes with something to show that don't answer, whose display is unplugged, or whose picture doesn't arrive |
| `storage` | less free disk space than the server keeps for itself |
| `backups` | nightly backups failed or older than two days; the site's backups and cloud copies failing or late; each only while it is turned on |

Disabled items are left out, and so is an area that isn't used (no cameras in the playlist, no
display boxes…); an area used with nothing wrong has one `ok` finding. The check only reads what the
server knows: it shows nothing on a screen and opens no video source, so it may run during a
service. A part that takes longer than 1.5 s is a `warning` that it couldn't be checked. Admins'
details (folders, storage locations, error texts) are not in the answer.

## Exports and printouts

<a id="exports-and-printouts"></a>Capability `exports`; any paired client. Downloads carry their
file name in `Content-Disposition` (`filename` in ASCII and `filename*` in UTF-8).

`GET /api/v1/presentations/{id}/export?format=pdf|png|jpeg&w=1920` (`SlideExportQuery`) renders
every enabled slide in document order as its thumbnail is drawn (over its background picture,
opaque; a video background is left out) at `w` px wide (320–3840, default 1920) and the canvas's
aspect: `pdf` (default) is one PDF with a page per slide (11 in wide, the slide's aspect),
`png` / `jpeg` a zip of pictures named `<name> 01.png`, … (stored, not compressed again). The
slides render one at a time behind live changes and thumbnails the operators wait for, without
holding up the live screens' frames. The file is written to the server's disk as the slides come
(`<data>/export-spool`, removed once sent) and then streamed, so a long export doesn't take the
server's memory; the server makes one export at a time (a second one waits for the first). `400`
a width out of range, an unknown format, a presentation without enabled slides or with more than
1000; `404` an unknown presentation; `503` the renderer isn't running; `507` the export would
leave less free disk than the server keeps (5 % of the disk plus 2 GiB).

`GET /api/v1/playlists/{id}/order-of-service?lyrics=true&ccli=true&notes=true`
(`OrderOfServiceQuery`, all off by default) → `OrderOfService {playlist, title, items,
license?}`: the playlist's enabled items in order (`kind`: `header`, `presentation`, `media`,
`videoInput`, `placeholder`, `other`; `title` as the playlist shows it). Asked for, a
presentation item has its words (`lyrics`: its sections in document order, each its enabled
slides' text, slides separated by an empty line), a song (a presentation with song metadata) its
copyright line (`ccli`, Settings ▸ CCLI's layout, lines joined with `\n`; the built-in layout
without the licence number, printed once in `license`), and its notes (the presentation's, then
its slides'); `license` is `CCLI Licence # …` when the CCLI lines are asked for and the number is
set (left out when the church's own layout already puts the number in the songs' lines). `GET …/order-of-service.pdf` (the same query and `paper=letter|a4`,
default `letter`) is the same as a PDF: headers as headings, the other items numbered, its text in
a sans-serif TrueType face from the server's fonts, embedded as a subset (`503` when the server
has none). `400` a folder, `404` an unknown playlist.

Printing happens in the client: Oriel's File ▸ Print… lays out the order of service (from the
JSON) or the slides' thumbnails for paper and opens the system's print dialog.

## Machine translation

<a id="machine-translation"></a>Offline machine translation of a presentation's slides into a second language (capability `translate`; `docs/DUAL-LANGUAGE-PLAN.md` §5). One model per language pair (OPUS-MT on candle, CPU), kept in the box's own model store (`<data>/cache/translate/<pair>/`), fetched from its publisher at a pinned revision and checked against a pinned SHA-256; never part of a package. Every proposal carries the notice **"Machine translation: check it, and check your licence allows a translation of this song"** and nothing is saved until the client keeps it.

| Route | |
|---|---|
| `GET /translate/models` | `TranslationModels {engine, models, notice}`: each `TranslationModel {id ("en-es"), from, to[], model, repo, revision, card, licence (SPDX), attribution, size (bytes), status, downloaded?, detail?}`; `status` is `notDownloaded`, `downloading` (`downloaded` bytes so far), `ready` or `failed` (`detail`, kept over a restart). Any client. |
| `POST /translate/models/{id}/download` | Starts fetching the pair (site admin; audited `translate.models.download`). `200` with the model; `404` for an unknown pair. Each file is hashed as it arrives; a size or SHA-256 mismatch fails the download and removes what was fetched. |
| `POST /translate/models/{id}/stop` | Stops a download (admin); the pair is `notDownloaded` again. |
| `DELETE /translate/models/{id}` | Removes the pair's files (admin; unloads it first). |
| `POST /translate/preview` | `TranslatePreview {presentation, slides?, to, from? ("en")}` → `202` with a `TranslateJob`. Any client: a preview only reads, and fetches the pair's model first when it is not on the box (models come on first use). `400` when no pair translates `from` → `to` (BCP 47; `es-MX` uses the `es` model) or for a bad code, `404` for an unknown presentation or slide, `409` with 32 previews kept. At most 500 slides. |
| `GET /translate/jobs/{id}` | The `TranslateJob {id, presentation, from, to, model, status, done, total, downloaded?, downloadSize?, detail?, slides, seconds?, notice}`; `status` is `queued` (one preview translates at a time), `downloading`, `translating` (`done` of `total` slides with text), `done`, `failed` (`detail`) or `cancelled`. `slides` (once `done`) holds `TranslatedSlide {slide, translation}` per slide with text, in order: the proposed `SlideTranslation` (each text element's lines translated one to one, blank lines kept, the slide's `layout` kept, `machine` set). Kept 10 minutes after it ends. |
| `DELETE /translate/jobs/{id}` | Cancels a preview (`204`; a download it started is stopped). |

**Keep** = one `setSlideTranslation {slide, translation}` per proposed slide (the layer as proposed, `machine` included); **Discard** = nothing (nothing was written).

## Transept

<a id="transept"></a>**Vesper Transept**, the livestream switcher (capability `transept`;
`docs/TRANSEPT-PLAN.md`). Its engine, IDN's `idn-switcher`, runs inside the Vesper server while
the box's Transept setting is on. It covers **PTZ cameras** and the **switcher core**: scenes,
program and preview, cut, take, the T-bar, transitions, fade to black and the program format,
and the **library** ([Inputs, scenes and layers](#transept-library)). Streams and recording are
[below](#transept-streams). The setting, the cameras, the inputs, the scenes, the global layers, the
transition, the format and the scenes last on program and preview are machine-local, kept in
`<data>/machine/transept.json` and kept across restarts.

While the engine runs and has a scene, its program output is announced on the network as
`HOST (Transept)` (`programPublished: true`); with no scene (no camera) it isn't. The preview and
the multiview aren't sent on the network.

Reads need any paired client; moving cameras, recalling, storing and naming presets, switching
(preview, program, cut, take, the T-bar, fade to black) and the transition need an
**operator**; the setting, a restart, the program format and adding, changing or removing
cameras need an **admin** (as in [Site access](#site-access-and-pairing): with access `open`
every paired PC is the site's admin). Refusals (`403`) and changes are audited as
`transept.settings`, `transept.restart`, `transept.format`, `transept.transition`,
`transept.camera.add|update|remove`, `transept.preset.store|rename`; moves, recalls and
switching aren't (a pan pad sends many a second, and a show many cuts).

| Route | |
|---|---|
| `GET /api/v1/transept` | `TranseptStatus {enabled, running, problem?, waitingForNode, programName?, programPublished, cameras: TranseptCameraEntry[], scenes: TranseptScene[], rundowns: TranseptRundown[], rundown: RundownState, switcher?: SwitcherStatus, format, runningFormat?, compositor?}` (`running`: the engine runs and can be operated, its scenes on it; `problem`: why it doesn't while enabled, absent while it starts; `programName`: `Transept` while it runs; `programPublished`: the program announced on the network; `switcher`, `runningFormat`, `compositor`: while the engine runs, see [Switching](#transept-switching)) |
| `PUT /api/v1/transept` | `PutTransept {enabled, confirm?}` (admins; the service's switch: `409 liveShow` while in use, without `confirm: true`): saved; the engine starts or stops → `TranseptStatus` (a failed start is `problem`, `running: false`) |
| `POST /api/v1/transept/restart` | (admins) the engine stopped and started again with the kept cameras → `TranseptStatus`; `409` while the setting is off |
| `GET /api/v1/transept/cameras` | `TranseptCameraEntry[]`, in the order they were added |
| `POST /api/v1/transept/cameras` | `PutTranseptCamera` (admins) → `201 TranseptCameraEntry`; `400` with `field` for a bad value, `409` a name taken (ignoring case) or 32 cameras already |
| `GET /api/v1/transept/cameras/{id}` | one `TranseptCameraEntry`; `404` |
| `PUT /api/v1/transept/cameras/{id}` | `PutTranseptCamera`, the camera whole (admins; `presets` absent keeps the names) → `TranseptCameraEntry`; its engine input is set up again (status back to `idle`), unless only `keepConnected` changed (absent: off) |
| `DELETE /api/v1/transept/cameras/{id}` | (admins) → `204` |
| `POST /api/v1/transept/cameras/{id}/move` | `CameraMove` (operators) → `TranseptCameraEntry` |
| `POST /api/v1/transept/cameras/{id}/presets/{n}/recall` | optional `RecallPreset {speed? (0–1, 1)}` (operators): moves to preset `n` (1–16) → `TranseptCameraEntry` with `status.movingTo: n` |
| `POST /api/v1/transept/cameras/{id}/presets/{n}/store` | (operators): where the camera is now becomes preset `n` → `TranseptCameraEntry` |
| `PUT /api/v1/transept/cameras/{id}/presets/{n}` | `RenamePreset {name}` (operators; 0–32 characters, `""` clears it) → `TranseptCameraEntry` |
| `GET /api/v1/transept/scenes` | `TranseptScene[]`, in order |
| `POST /api/v1/transept/preview` | `PutBus {scene}` (operators): the scene on preview → `SwitcherStatus` |
| `POST /api/v1/transept/program` | `PutBus {scene}` (operators): the scene straight on program, a cut (preview stays, unless it was that scene: then the old program goes to preview) → `SwitcherStatus` |
| `POST /api/v1/transept/cut` | (operators) program and preview swapped at once → `SwitcherStatus` |
| `POST /api/v1/transept/take` | (operators) the transition run from where it is to its end → `SwitcherStatus` |
| `POST /api/v1/transept/tbar` | `TbarMove {position (0–1), release?}` (operators): the T-bar; 1 completes the transition. `release: true` (the operator let go): from 0.5 on the transition runs to its end, short of it the T-bar goes back to 0 (program unchanged) → `SwitcherStatus` |
| `POST /api/v1/transept/ftb` | optional `FadeToBlack {on?}` (operators): fade to black on or off; absent, the other way from now (the UI's hold before it is the UI's) → `SwitcherStatus` |
| `PUT /api/v1/transept/transition` | `TranseptTransition {kind, durationMs, soft?, pattern?, invert?}` (operators): the next transition, saved → `TranseptTransition`; `400` with `field` (`durationMs` outside 100–10000, `soft` outside 0–0.2, or 0–1 for `luma`; `pattern` missing or not an input for `luma`) |
| `PUT /api/v1/transept/format` | `PutTranseptFormat {format?: TranseptFormat}` (admins): the program format, saved; a running engine at another format is restarted in it → `TranseptStatus`; `{}`: the default |

A camera (`TranseptCamera`) is `{id, name (1–64 characters), model, source?, keepConnected, control, presets}`:

- `model`: `generic` (the default: the control as given) or `ptzOptics`. A PTZOptics camera
  takes plain VISCA (no Sony header): `transport` `tcp` (the default clients fill in, port
  5678) or `udp` (port 1259); `ip` is refused (`400`, `field: "control.transport"`). Its port,
  when not given, is written in as its transport's default, and can be changed. Presets use the
  standard VISCA recall and store. (PTZOptics' HTTP-CGI control isn't used.)

- `source`: its picture, an IDN or NDI®-compatible network source (`HOST (name)` or
  `host:port`); absent for a camera only moved from here.
- `keepConnected`: off by default. On, its picture is received and decoded all the time, so it is
  there at once when a scene uses it; off, the engine connects it when a scene on program or
  preview uses it and lets go of it about 10 s after none does. It costs the network load of one
  more picture (often 100 Mb/s or more) and some processor time.
- `control`: `{"kind": "none"}` (not moved from here), `{"kind": "network"}` (over its own
  network video connection: an IDN or NDI®-compatible PTZ camera; needs `source`, `400` with
  `field: "control"` otherwise) or `{"kind": "visca", "transport": "ip" | "tcp" | "udp",
  "address", "port"?, "replyTimeoutMs"?}`: VISCA over IP (Sony's framing over UDP, port 52381
  by default), plain VISCA over TCP (5678) or over UDP (1259). `address` is an IP address or
  host name without a port (`400` with `field: "control.address"`). `replyTimeoutMs` (50–60000,
  absent: 1000; `400` with `field: "control.replyTimeoutMs"` outside that) is how long the
  camera has to answer a command before it reads `unreachable`.
- `presets`: always all 16, `{number, name}` in order (`name` `""`: none given, show
  "Preset N").

`CameraMove` is one of (`move` names it):

| Body | |
|---|---|
| `{"move": "drive", "pan": −1…1, "tilt": −1…1, "speed"?: 0…1}` | pan and tilt (right and up positive; 0 stops that axis), each times `speed` (1): the pan pad |
| `{"move": "zoom", "speed": −1…1}` | wide (negative) or tele (positive) at that speed; 0 stops |
| `{"move": "focus", "focus": "auto" \| "near" \| "far" \| "stop", "speed"?: 0…1}` | auto focus; or by hand: `near` and `far` at `speed` (1; 0 stops), `stop` ends it (the camera is put in manual focus first and stays there until `auto`) |
| `{"move": "stop"}` | stops pan, tilt and zoom |
| `{"move": "home"}` | the camera's home position |

Errors of moves, recalls and stores: `404` no such camera, `400` a preset outside 1–16,
`409` Transept off, a camera with control `none`, or one that couldn't be set up (its
`lastError` says why), `503 unavailable` the command couldn't be sent (the status then reads
`unreachable` with the error).

**Status.** Each `TranseptCameraEntry` carries `status: CameraStatus {state, lastError?,
reply?, replyError?, movingTo?, lastPreset?}`. `state` is `off` (the engine isn't running),
`noControl`, `idle` (set up, nothing sent yet), `online` (the last command went out and, for a
VISCA camera, the camera answers), `unreachable` (the last command couldn't be sent, or a VISCA
camera left a command unanswered for its `replyTimeoutMs`, over UDP too; `online` again with its
next reply) or `error` (the camera can't be moved as set: network control without a source, a
control the engine refused). `reply` is a VISCA camera's last reply (`ack`, `done` or `error`,
with VISCA's error code in `replyError`, e.g. 65 = 0x41 "not executable now"). `movingTo` is the
preset being recalled: it clears when a VISCA camera's reply says `done`, at the next move, or
after 5 seconds (a backstop, and the only end for a camera moved over its network connection);
`lastPreset` is the preset last recalled or stored (a drive, zoom or home clears it).

<a id="transept-switching"></a>**Switching.** Only scenes go on program and preview. Every
camera has a scene of its own (`TranseptScene {id, name, camera?, layers}`), made when the
camera is added, named as the camera (renamed with it, keeping its ID) and removed with it; it
shows the camera's picture full frame (one layer, `{id: 1, source: {kind: "camera", camera},
…}`; black while the camera has no `source`). Scenes made here are in
[Inputs, scenes and layers](#transept-library). A camera changed stays on program through its scene. The
engine fills program and preview with the first scenes; the scenes last on program and preview
are put back when the engine starts again (a restart, a format change, a server restart).

`SwitcherStatus {program?, preview?, transition, inTransition, position, ftb, ftbLevel, tally}`:
`program` and `preview` are scene IDs; `transition` the next one; `inTransition` a take running
or the T-bar off its ends, `position` where the transition is (0–1); `ftb` fade to black on,
`ftbLevel` how far (0–1). `tally` is `TranseptTally {program, preview}` from the engine's state:
the IDs of the cameras, inputs and scenes shown on program (on air) or on preview, themselves or
as a shown layer of a scene there (nested scenes and global layers too), each list sorted (the
vertical version's `SwitcherStatus` has none). Errors of switching: `404` no such scene, `400` a bad body, `409`
Transept off or the engine refused (its reason in `message`).

`TranseptTransition {kind, durationMs, soft?, pattern?, invert?}`: `kind` is `cut`, `mix` (the
default, 1000 ms), `fade` (through black), `wipeLeft`, `wipeRight`, `wipeUp`, `wipeDown`,
`wipeCircle` or `luma`; `soft` a wipe's soft edge (0–0.2 of the frame, absent: hard), a luma
wipe's 0–1. A **luma wipe** shows the new scene where its `pattern` input's picture (an input's
ID, usually a greyscale still) is darker than the transition's position, lighter first with
`invert: true`; `pattern` and `invert` are dropped for the other kinds. Stingers come later
(the engine takes a stinger's clip as a file input, which Vesper doesn't add yet).

`TranseptFormat {resolution, fps}`: `resolution` `"1280x720"`, `"1920x1080"`, `"2560x1440"`,
`"3840x2160"`, `"1080x1920"` (a vertical program) or `"1080x1080"` (square; neither has a
vertical version); `fps` `"25"`, `"29.97"`, `"30"`, `"50"`, `"59.94"` or `"60"`. `format` is the one
set (absent from the file: the default, 1920 × 1080 at 30 where the engine composites on the
GPU, 1280 × 720 at 30 on the CPU); `runningFormat` the one the engine runs at. `compositor` is
the engine's `gpu` or `cpu` (with its reason when it fell back to the CPU): the engine composites
on the server renderer's GPU device when that is a hardware GPU.

`waitingForNode`: the engine started before this machine's IDN Node was there, so its outputs on
the network take no receiver (they would be unencrypted); they open by themselves once the Node is
there, nothing that runs interrupted. Recordings and streams go on meanwhile.

**Event.** `transeptChanged {transept: TranseptStatus}` on the WebSocket (also with
`?stream=events`) whenever the status differs from the last one sent: the setting, the engine, a
camera added, changed or removed, a camera's state, `lastError`, `reply`, `movingTo` or
`lastPreset`, the scenes, the inputs (and their problems), the global layers, the multiview's
layout, the switcher (buses, transition, the T-bar's position while a transition runs, at most
about 25 a second, fade to black), the format and the compositor.

### Inputs, scenes and layers

<a id="transept-library"></a>Capability `transeptLibrary`. Besides the cameras, Transept keeps
**inputs**, **scenes made here** and **global layers**; `TranseptStatus` carries them as
`inputs: TranseptInputEntry[]`, `scenes` (the cameras' and these, in order) and
`globalLayers: SceneLayer[]`, plus `multiview: MultiviewTile[]`. Reads need any paired client.
Scenes and titles (the collection's documents, see [below](#transept-documents)) are made and
changed by an **operator**, as are showing and hiding layers and a title's live text; the other
inputs and the global layers need an **admin**. Changes and refusals are audited as `transept.input.add|update|remove`,
`transept.scene.add|update|remove|order`, `transept.global.add|update|remove` and
`transept.title.text`; showing and hiding layers isn't (a refusal is).

| Route | |
|---|---|
| `GET /api/v1/transept/inputs` | `TranseptInputEntry[]`, in the order they were added |
| `POST /api/v1/transept/inputs` | `PutTranseptInput {name, source}` (admins; a title: operators) → `201 TranseptInputEntry`; `400` with `field`, `409` a name taken (ignoring case) or 64 inputs already |
| `GET /api/v1/transept/inputs/{id}` | one `TranseptInputEntry`; `404` |
| `PUT /api/v1/transept/inputs/{id}` | `PutTranseptInput`, whole (admins; a title that stays a title: operators) → `TranseptInputEntry`; a new name or a title's text is changed in place, anything else sets the input up again (every scene showing it follows) |
| `DELETE /api/v1/transept/inputs/{id}` | (admins; a title: operators) → `204`; `409` while a layer, a global layer or the luma wipe uses it (`message` names them) |
| `PUT /api/v1/transept/inputs/{id}/text` | `PutTitleText {text, subtext?}` (operators): a title's lines, live (`subtext` absent: kept) → `TranseptInputEntry`; `409` not a title |
| `GET /api/v1/transept/fonts` | the font families titles can use (`409` Transept off) |
| `POST /api/v1/transept/scenes` | `PutTranseptScene {name, layers}` (operators) → `201 TranseptScene`; `400` with `field` (`name`, `layers`, `layers[n].source`, `…rect`, `…crop`, `…opacity`, `…fade`, `…name`), `409` a name taken or 64 scenes already |
| `GET /api/v1/transept/scenes/{id}` | one `TranseptScene`; `404` |
| `PUT /api/v1/transept/scenes/{id}` | `PutTranseptScene`, whole (operators) → `TranseptScene`; `409` a camera's own scene |
| `DELETE /api/v1/transept/scenes/{id}` | (operators) → `204` (off the buses with it); `409` a camera's own scene, or one another scene shows |
| `POST /api/v1/transept/scenes/{id}/duplicate` | (operators) a copy made here, named `<name> copy` (a camera's scene too: that is how it becomes editable) → `201 TranseptScene` |
| `PUT /api/v1/transept/scene-order` | `SceneOrder {scenes}` (operators): every scene's ID once, in the new order → `TranseptScene[]`; `400` otherwise |
| `POST /api/v1/transept/scenes/{id}/layers/{layer}/visible` | `LayerVisible {on}` (operators): the layer shown or hidden, fading over its `fade`; kept → `TranseptScene`; `404` no such layer |
| `GET /api/v1/transept/global-layers` | `SceneLayer[]`, bottom to top |
| `POST /api/v1/transept/global-layers` | `SceneLayer` (admins; `id` ignored) → `201 SceneLayer` (numbered from 1); `409` 8 already, or a scene with no room left |
| `PUT /api/v1/transept/global-layers/{id}` | `SceneLayer`, whole (admins) → `SceneLayer` |
| `DELETE /api/v1/transept/global-layers/{id}` | (admins) → `204`: out of every scene |
| `POST /api/v1/transept/global-layers/{id}/visible` | `LayerVisible {on}` (operators): shown or hidden in every scene, each fading over the layer's `fade`; kept → `SceneLayer` |

**Inputs.** `TranseptInput {id, name, source: TranseptInputSource}`; `TranseptInputEntry` adds
`problem?`, why it shows nothing while the engine runs (a still that can't be read, the engine's
refusal). `TranseptInputSource` by `kind`:

- `network {source}`: an IDN or NDI®-compatible source, `HOST (name)` or `host:port`, received
  only while it is in use;
- `still {media}`: an image from Vesper's media library (a media asset's ID; `400` on
  `source.media` when there is no such image), read once when the engine starts or the input is
  set, fitted within the program, its transparency keyed;
- `colour {colour}`: `#rrggbb`;
- `screen {screen}`: one of this server's **Vesper screens** (a screen's ID; `400` on
  `source.screen` otherwise), rendered here and handed to the switcher with no network hop at
  up to the program's rate whenever its picture changes, its transparency keyed (a lower-third
  screen with alpha keys over a camera). A screen that is off shows nothing;
- `title {title: TranseptTitle}`: text drawn by the switcher. `TranseptTitle {style, text,
  subtext, font, colour?, background?}`: `style` `lowerThird` (a band lower left; the default),
  `centre` or `top` (a band across the top); `text` and `subtext` at most 200 characters each
  (`subtext` `""`: one line); `font` an installed family (`GET …/fonts`; `""` the default sans
  serif); `colour` the text's `#rrggbb` (white), `background` the band's `#rrggbb[aa]` (a
  translucent dark band; `#00000000` none);
- `preset {camera, preset}`: a camera's preset 1–16: shows the camera, and the engine moves it to
  the preset when a scene showing this input goes to preview (not while the camera is on air
  through another input) or straight to program. Its camera isn't removed while it exists.

**Scenes and layers.** A camera's own scene (`camera` set) follows its camera and isn't edited;
duplicate it to make an editable one. The scenes made here and the titles are documents of the
collection ([below](#transept-documents)); `TranseptScene.problem?` says why some of a scene's
layers show nothing on this box (`input missing: …`). A scene made here holds up to 16 layers, the global layers
counted (`layers.length + globalLayers.length ≤ 16`). `SceneLayer {id, name, source, rect, crop,
opacity, visible, fade}`: `id` the layer's number in its scene, kept while it stays (`0` or
absent in a request: a new layer, numbered by the server; the numbers of a scene sent back are
kept); `source` a `LayerSource` (`camera {camera}`, `input {input}`, `scene {scene}` — another
scene, nested at most 4 deep and never itself — or `colour {colour}`); `rect` `[x, y, w, h]` as
fractions of the frame (absent: `[0, 0, 1, 1]`; may reach past the frame); `crop` `[x0, y0, x1,
y1]` of the source (absent: all of it); `opacity` 0–1 (1); `visible` (true); `fade` seconds it
fades in or out over when shown or hidden, 0–10 (0.5). Layers are drawn bottom to top, then the
global layers on top. A global layer is a `SceneLayer` too (its `id` its number among the global
layers), drawn over every scene; it shows a camera, an input or a colour, not a scene.

**Multiview.** `multiview: MultiviewTile[]` is the engine's multiview as laid out now (the
`inputs` stream of the [preview video](#transept-video) is its picture): each tile's `kind`
(`program`, `preview`, `camera`, `input`, `scene` or `other`), `id` (the camera's, input's or
scene's), `rect` `[x, y, w, h]` as fractions of the picture and `label` (its label strip, along
its bottom). A client crops the stream's picture by these to show a live thumbnail per scene or
input. Empty while the engine isn't running; it changes as inputs and scenes come and go.

<a id="transept-multiview-layout"></a>**The multiview's layout** (capability `transeptThumbs`):
`multiviewLayout` (a `MultiviewLayout`) is the layout chosen: `all` (the default: the engine's
own, every camera, input and scene below preview and program), `scenes` (only the scenes, in
their order), `cameras` (only the cameras) or `buses` (only preview and program, side by side).
`PUT /api/v1/transept/multiview` with `PutMultiviewLayout {layout}` (admins, audited as
`transept.multiview`) sets it → `TranseptStatus`: kept in the machine's settings, applied to the
running engine at once (no restart) and again at every start and whenever scenes, cameras or
inputs change. It changes nothing on program.

**Scene thumbnails** (capability `transeptThumbs`): `GET /api/v1/transept/scenes/{id}/thumbnail`
is a scene's picture as a JPEG 320 wide (the program's shape), drawn by the engine whether the
scene is on a bus or not, for a scene the multiview doesn't show live. Any paired client (a
`token` in the query for an `<img>`). The server keeps the last one per scene and draws a new
one at most every 3 s, or (a scene changed: its layers, the global layers) at most every 0.5 s,
so any number of clients can ask; the scene's inputs come into use at a thumbnail's size for a
few seconds after each, so asking every few seconds shows them live. `ETag` / `If-None-Match`
→ `304` while it is the same picture. `404` no such scene, `409` the engine isn't running.

### Scenes and titles as documents

<a id="transept-documents"></a>The **scenes made here** and the **titles** are documents of the
collection the box shows (kinds `transeptScene` and `transeptTitle`, in
`portable/transeptScene/` and `portable/transeptTitle/` of the collection), so the Codex
carries them like its other documents: packages and exports of
a collection, Open from (`CreatePackage.items` takes `transeptScene`, with the titles and
scenes it shows, and `transeptTitle`; `CollectionItems.transeptScenes` / `transeptTitles` list
them), the trash and `documentChanged`; a show box shows its Codex's and writes through to it.
Every box showing the collection has them. The cameras and their own scenes, the other inputs,
the global layers, the rundowns and the rest stay the box's (`machine/transept.json`, in its
settings backups); the settings backups no longer hold the scenes and titles (the collection's
backups do: an export, a sync).

- **Through Transept's routes** (above, unchanged): a scene or title made, changed, duplicated
  or removed there is written into the collection (checked against the box first), then
  shown; `503` and nothing changed when the collection can't take it (a show box whose Codex
  can't be reached).
- **As documents** (any change from elsewhere is taken by the box's Transept at once, the
  running engine following):

| Route | |
|---|---|
| `GET /api/v1/transept-scenes` | `TranseptSceneEntry[]` (`TranseptSceneDoc {schemaVersion, id, name, sortKey, layers, vertical?, names?}` + `revision`), by sort key |
| `POST /api/v1/transept-scenes` | a partial `TranseptSceneDoc` (operators and admins, viewers `403`; `id` and `name` filled in when absent, last place) → `201`; `400` with `field` (a document's checks: a UUID, a name, at most 16 layers each in range, never showing itself; what its layers show needn't be on this box) |
| `GET`, `PUT`, `DELETE /api/v1/transept-scenes/{id}` | one; whole, `If-Match` (operators); into the trash (operators) → `204` |
| `GET`, `POST /api/v1/transept-titles`, `GET`, `PUT`, `DELETE …/{id}` | the same for `TranseptTitleDoc {schemaVersion, id, name, sortKey, title: TranseptTitle}` (`TranseptTitleEntry`) |

- **Input missing:** a scene naming a camera, an input or a scene this box doesn't have (made
  on another box) is kept: that layer shows nothing and `TranseptScene.problem` says
  `input missing: …` (naming the layers) until one exists here. A scene document carries the
  names of the cameras and inputs it shows (`names`: ID → name); a box without that ID shows
  its camera or input of the same name (ignoring case), also once one is added or renamed (the
  scene is then saved with this box's ID, its name kept). A layer showing a camera's own
  scene is written into the document as a layer of that camera (the same picture; a camera's
  scene ID is the box's own). It stays editable here; its missing layers are kept as they are.
  Scenes from documents that show each other in a loop, or nest too deep, say so in
  `problem` (they show nothing). An operator's shown/hidden state is dropped for a layer whose
  source a document change replaced.
- **The box's own show-time state** is never a document change: layers shown or hidden by
  operators and a title's live text (`…/visible`, `…/text`) are kept on the box where they
  differ from the documents (until the scene or title is changed here), and so is the order of
  the scenes (`scene-order`; scenes new in the collection go last, by sort key).
- A settings file from before (an older server's, a settings backup restored) has its scenes and
  titles moved into the collection at the next start or restore.
- `CollectionCounts` has `transeptScenes` and `transeptTitles`.

### Rundowns

<a id="transept-rundowns"></a>Capability `transeptRundowns`. Transept keeps its own **rundowns**
(not Oriel's playlists): a service's items in order, each with the scene it uses. They are kept
in `machine/transept.json` with the rest of Transept's settings (so the settings backups carry
them). Admins write them (audited as `transept.rundown.add`, `.update`, `.remove`, `.order`);
operators pick the active rundown and step through it (not audited). The status carries them:
`TranseptStatus.rundowns: TranseptRundown[]` (in the order they were made) and
`TranseptStatus.rundown: RundownState` (where the show is), in `transeptChanged` too.

| Route | |
|---|---|
| `GET /api/v1/transept/rundowns` | `TranseptRundown[]` |
| `POST /api/v1/transept/rundowns` | `PutTranseptRundown {name, date?, items}` (admins) → `201 TranseptRundown`; `400` with `field` (`name`, `date`, `items`, `items[n].title`, `items[n].scene`, `items[n].notes`, `items[n].length`, `items[n].transition.<field>`), `409` 64 rundowns already |
| `GET /api/v1/transept/rundowns/{id}` | one `TranseptRundown`; `404` |
| `PUT /api/v1/transept/rundowns/{id}` | `PutTranseptRundown`, whole (admins) → `TranseptRundown`; an item's `id` is kept when it is one of the rundown's (any other, absent or given twice: a new item) |
| `DELETE /api/v1/transept/rundowns/{id}` | (admins) → `204`; the active rundown is no longer active |
| `POST /api/v1/transept/rundowns/{id}/duplicate` | (admins) a copy named "<name> copy", its items with new IDs → `201 TranseptRundown` |
| `PUT /api/v1/transept/rundowns/{id}/item-order` | `RundownItemOrder {items}` (admins): every item's ID once, in the new order → `TranseptRundown`; `400` otherwise |
| `GET /api/v1/transept/rundown` | `RundownState` |
| `PUT /api/v1/transept/rundown` | `PutActiveRundown {rundown?}` (operators): the active rundown (absent: none) → `RundownState`; the same one again keeps where the show is, another starts at its top with nothing cued; `404` no such rundown |
| `POST /api/v1/transept/rundown/go` | `GoToItem {item}` (operators): the item's scene on preview → `RundownState`; `404` not an item of the active rundown, `409` no rundown active or Transept off |
| `POST /api/v1/transept/rundown/next`, `…/previous` | (operators) goes to the item after (before) the one gone to last, else the one on air; with neither, `next` goes to the first → `RundownState`; `409` past the end (the start), no rundown active or Transept off |

`TranseptRundown {id, name (1–64 characters), date? (YYYY-MM-DD), items: RundownItem[]}` (at most
64 rundowns, 200 items each). `RundownItem {id, title (1–100 characters), scene (a scene's ID),
notes (at most 2000 characters, `""`), length? (planned seconds, 1–43200), transition?
(TranseptTransition, checked as `PUT …/transition` checks one)}`.

**Going to an item** puts its scene on **preview**, never straight to program: Take (or Cut, or
the T-bar) stays the operator's. An item with its own `transition` makes it the next transition;
going to an item without one puts back the transition from before, unless the operator changed
it meanwhile.

`RundownState {rundown?, cued?, onAir?, onAirSince?, held?, next?}` (all absent: no rundown
active; not kept, so a server restart starts with none):

- `cued`: the item gone to last (its scene was put on preview); steps go from it.
- `onAir`: the item on air. The cued item goes on air when its scene goes to program (the program
  bus changing to it, or a cut, take or completed T-bar while its scene is on preview or already
  on program, so two items in a row on one scene work too). `onAirSince`: when, in ms since the
  Unix epoch by the server's clock; the elapsed time is `now − onAirSince` and with the item's
  `length` the time left (a client on another machine relies on both clocks being set).
- `held: true`: program has left the on-air item's scene (a scene picked by hand went to
  program); it clears when that scene is back on program or the next item goes on air.
- `next`: the item `next` would go to (absent: the end).

**In use:** a scene a rundown item uses isn't removed, nor a camera whose own scene one uses, nor
an input an item's luma wipe uses as its pattern (`409` naming the rundown). An item whose scene
was taken away otherwise (a settings restore) answers `404` when gone to.

### Captions

<a id="transept-captions"></a>Capability `transeptCaptions`. Transept puts caption lines into the
**stream's and the recordings' video** as CEA-608 closed captions (roll-up, two rows, what YouTube
and players show; A/53 in the H.264 stream of every live destination and the program's
recording, not ISO camera recordings), draws them **in the picture** as a band at the bottom over
every scene, or both. The lines come from **Vesper's live captions** (their final lines, the
transcription the screens show; drafts never) and from an **operator typing one** (the fallback,
taken whatever the source). The setup and whether they are on are kept in
`machine/transept.json` (so settings backups carry them). Admins set them up (audited as
`transept.captions.set`); operators turn them on and off (audited, `transept.captions.on`) and
type lines (not audited; the text never is). The status carries them:
`TranseptStatus.captions: TranseptCaptionsStatus`, in `transeptChanged` too.

| Route | |
|---|---|
| `GET /api/v1/transept/captions` | `TranseptCaptionsStatus` |
| `PUT /api/v1/transept/captions` | `TranseptCaptions {mode, source, lines, clearAfterS}` (admins), whole → `TranseptCaptionsStatus`; `400` with `field` (`lines`, `clearAfterS`) |
| `PUT /api/v1/transept/captions/on` | `PutTranseptCaptionsOn {on}` (operators) → `TranseptCaptionsStatus`; `409` turning them on while `mode` is `off` |
| `POST /api/v1/transept/captions/line` | `TranseptCaptionLine {text}` (operators): a line now → `TranseptCaptionsStatus`; `400` (`text`: 1–200 characters after spaces are collapsed, no control characters), `409` captions off, not set up, or Transept not running |

`TranseptCaptions`: `mode` `off` (not set up; the default), `closed` (closed captions),
`picture` (in the picture) or `both`; `source` `vesper` (Vesper's live captions and typed lines;
the default) or `manual` (typed lines only); `lines` the roll-up lines shown in the picture (1–3,
default 2; the closed captions are always the engine's two rows); `clearAfterS` the quiet
seconds before the lines clear, in the picture and the closed captions (0–60, 0 never, default
6).

`TranseptCaptionsStatus {settings, on, lines, lastLine?, problem?}`: `lines` the lines on now,
oldest first (empty after `clearAfterS` quiet seconds, while off or while Transept isn't
running); `lastLine` the last line sent (kept after the lines clear, not across a restart);
`problem` why the picture's band couldn't be made (the engine refused its layer).

**In the picture** the band is a global layer of its own on top of every scene's layers and the
library's global layers (it isn't one of `globalLayers`; in a scene with all 16 layers it takes
the top one's place). Vesper's live captions reach Transept only while they run on this server
(`/api/v1/captions/config` `enabled`, any source, including an external captioner's
`POST /api/v1/captions/lines`).

### Streams

<a id="transept-streams"></a>Capability `transeptStreams`. Transept's **program** (with the
stream's sound) is sent live to RTMP, RTMPS and SRT destinations and recorded to the server's
disk through IDN's FFmpeg gateway, in this process. Streams and recordings take the program's
size and frame rate; their bit rate is the quality preset's, scaled to the format. They ride
out a bad connection: each ingest reconnects by itself, an `adaptive` one lowers its bit rate
while the upload can't keep up (never under 1.5 Mbit/s) and raises it again after a good minute,
and a destination may send to a **backup ingest** at the same time. While anything streams or
records, `PUT /api/v1/transept/format` answers `409`. Turning Transept off stops every stream
and the recording; an engine restart keeps them (a short gap, the same file). Vesper's screen
recording and streaming (`/api/v1/streaming`, capability `streaming`) are separate: other
targets, settings and keys.

Reads need any paired client. Going live, stopping, recording and pausing need an
**operator**; destinations (and their keys) and the recording settings an **admin**. Changes
and refusals are audited as `transept.stream.*` and `transept.recording.*`, never with a URL or
key.

| Route | |
|---|---|
| `GET  /api/v1/transept/streams` | `TranseptStreamsSettings {destinations, recording, recordingsFolder, encoder?}` |
| `GET  /api/v1/transept/streams/status` | `TranseptStreamsStatus` (below) |
| `POST /api/v1/transept/streams/destinations` | `PutTranseptDestination` (admins) → `201 TranseptDestination`; at most 16 |
| `PUT  /api/v1/transept/streams/destinations/{id}` | `PutTranseptDestination`, whole (admins) → `TranseptDestination`; `409` while it is live |
| `DELETE /api/v1/transept/streams/destinations/{id}` | (admins) → `204`; `409` while it is live |
| `POST /api/v1/transept/streams/live` | optional `{destinations?: [id]}` (operators): those, or every `selected` one, live → `TranseptStreamsStatus` |
| `POST /api/v1/transept/streams/stop` | optional `{destinations?: [id]}` (operators): those, or every live one, stopped → `TranseptStreamsStatus` |

`PutTranseptDestination {name, service, url?, backup, backupUrl?, key?, quality, adaptive,
selected}`: `service` is `custom` (the default: `url` needed, `rtmp://`, `rtmps://` or
`srt://`), `youTube` (`url` defaults to `rtmps://a.rtmps.youtube.com:443/live2`, and with
`backup` the backup ingest `rtmps://b.rtmps.youtube.com:443/live2?backup=1`) or `facebook`
(`rtmps://live-api-s.facebook.com:443/rtmp`; a backup needs `backupUrl`). `quality` is `low`,
`standard` (the default), `high` or `best`: 3, 4.5, 6 or 9 Mbit/s at 1920 × 1080 and 30 fps,
scaled by the picture's size and by 1.5 above 30 fps (at most 50). `adaptive` and `selected`
default to `true`; `selected` destinations are what **Go live** starts. `mix` (capability
`transeptVertical`) is `main` (the default, left out) or `vertical`: the destination sends the
vertical version instead (below); going live with one while the vertical version isn't made
answers `409`. Its bit rate is worked out for 1080 × 1920 at the program's rate. A vertical
stream (and the vertical recording) carries the stream mix, as program does (see "Stream mix").

**Stream keys are secrets.** `key` is written, never read: absent keeps the kept key (while the
URL names the same server), `""` removes it. RTMP(S) sends to `url/KEY`; SRT adds the key as the
URL's `streamid`. A `TranseptDestination` says only `keySet` and `keyHint` (the last 4
characters of a key longer than 8); an SRT URL's query values (passphrase, stream ID) read as
`***` (send the URL back unchanged to keep them). Keys are kept in
`<data>/machine/transept-streams.json`, readable by the server's account only, never in
settings backups, never logged. A YouTube or Facebook destination without a key can't go live
(`400`).

`TranseptStreamsStatus {streams, recording?, disk, alerts, busy}`: each live destination's
`TranseptStreamStatus {destination, name, startedMs, durationS, state, error?, health, problem?,
sentKbps, videoKbps, targetKbps, dropped, skippedPictures, reconnects, bytes, backup?, encoder, mix?}`
(the backup ingest's numbers in `backup`). `state` is `connecting`, `live`, `reconnecting` (a
connection failed, and until one works again, also while it tries; `error` while it waits) or
`failed`; `health` is `ok`, `warning` (live but struggling: a lowered bit rate, a
slow upload, skipped pictures, dropped packets; `problem` says which) or `error` (not sending).
`encoder` names the H.264 encoder ("VA-API", "NVENC", "OpenH264 (CPU)"): the GPU's, else the
CPU's; a GPU encoder failing at run time is replaced by the CPU's inside the engine's library,
which this doesn't show. A problem lasting 5 s becomes a `TranseptAlert {level, about, text,
sinceMs}` (`about`: the destination's ID or `recording`; `level` `ok`: that something is over). `busy`: something streams or records.

**Event.** `transeptStreamsChanged {streams: TranseptStreamsStatus}` whenever it changes: a
start or stop at once, and while anything runs at most once a second (its numbers).

### Recording

| Route | |
|---|---|
| `PUT  /api/v1/transept/recording/settings` | `TranseptRecordingSettings` (admins) → `TranseptStreamsSettings`; from the next recording |
| `POST /api/v1/transept/recording/start` | (operators) → `TranseptStreamsStatus`; `409` already recording or Transept off, `507` too little free space |
| `POST /api/v1/transept/recording/stop` | (operators) the files finished → `TranseptStreamsStatus`; `409` not recording |
| `POST /api/v1/transept/recording/pause` | `{paused}` (operators): pauses or resumes, one file without the paused part → `TranseptStreamsStatus` |
| `GET  /api/v1/transept/recordings` | `TranseptRecordingFile[] {name, bytes, modifiedMs, durationS?, recording}`: the folder's MP4 and MKV files, newest first (at most 500) |

`TranseptRecordingSettings {container, quality, folder?, name, splitMinutes, splitMb, iso,
isoWithout?, isoInputs?, autoRecord, minFreeGb}`: `container` `mp4` (fragmented: a crash loses at most the last
fragment) or `mkv`; `quality` 8, 12, 20 or 40 Mbit/s at 1080p30 (`high` by default), scaled as
for streams; `folder` an absolute folder on the server (absent: `<data>/recordings/transept`);
files are named `NAME YYYY-MM-DD HH-MM-SS.mp4` (`name` defaults to `Transept`); `splitMinutes` /
`splitMb` start a new part (`…-2.mp4`, …) at the next keyframe after that long or that much
(`0`: never); `iso` records cameras on their own beside the program (`… - Cam 1.mp4`, every
program frame with the program's time stamps, so the files line up in an editor): every camera
but those in `isoWithout` (IDs; one added later is recorded too, from the next recording), and the
other video inputs in `isoInputs` (`screen` and `network` inputs; unknown IDs and other inputs are
dropped); `autoRecord`
starts the recording when going live and none runs (if it can't, the streams still go live and
an alert says why); `vertical` (default `false`) records the vertical version beside the program
while it is made (`… - Vertical.mp4`, its own encode, lined up with the program). A recording doesn't start with less free space than `minFreeGb` (default 5)
or than 15 minutes of it would take, and stops (an alert) when the disk falls under half of
`minFreeGb`.

**When a file begins.** Every file of a recording says when its first picture was: `creation_time`
(UTC, whole seconds) and a timecode, the server's time of day, counted in the program's frames. All
files count from the same start, so two files' timecodes are apart by exactly the frames between
their first pictures: an editor lines them up by timecode, though the files begin a few frames after
each other. Each part of a split recording has its own.

**The stream comes first.** While the machine can't keep up (an encoder of the program or a stream
skips pictures, the program's recording waits a second and more for the disk, the program itself is
late), the files of cameras and inputs on their own take every second picture, then none
(`isoPictures` `half`, `none`): a step when trouble lasts 2 s or is back within 10 s, one back after 20 s without. Their sound
and timing go on. An alert about `recording` says so, and for a minute after that it is over
(level `ok`). The vertical version's file isn't touched.

`TranseptRecordingStatus {folder, file, state, error?, health, problem?, paused, startedMs,
durationS, bytes, videoKbps, skippedPictures, encoder, isos, isoPictures, vertical?}`: `durationS` doesn't count paused
time; each ISO is `{camera, input?, name, file, state, error?, bytes, skippedPictures}` (`camera` empty
and `input` its ID for an input that is no camera), and `vertical` the vertical
version's file in the same shape (`camera` empty). `disk` in the status is
`TranseptDiskStatus {folder, freeBytes?, bytesPerHour, neededBytes, secondsLeft?, atCurrentRate,
low}`: what an hour takes with the settings (the program, and each file on its own) and the
least free space a recording starts with; `secondsLeft` how long recording can go on (the free
space less the half of `minFreeGb` where a recording stops), at the running recording's own
rate over every file it writes once it has run 30 s and isn't paused (`atCurrentRate`), else at
`bytesPerHour`; `low` under 10 minutes of it (`TRANSEPT_DISK_LOW_S`) or less free than
`neededBytes`.

### Vertical version

<a id="transept-vertical"></a>Capability `transeptVertical`. A **second mix** of the engine,
1080 × 1920, made beside the program for Shorts and Reels while the setting is on and the program
is landscape (a `1080x1920` or `1080x1080` program has none; the setting stays). It is on the
network as `HOST (Transept Vertical)`. Its **mode** (`VerticalMode`) is `follow` (the default) or
`separate`. **Following program** (the engine's `add_following_mix`), it takes program's scenes
and transitions, the centre of each bus's program-size picture cropped to 9:16 by the engine: no
second operator. Its own preview, program, cut and take answer `409`, its `switcher` in the status
is program's, `vertPreview` says it has no preview of its own, and the scenes' vertical framing
isn't used (the engine crops program's pictures; it draws no scene for the tall frame). **Switched
on its own** (`separate`, `add_mix`) it has **its own buses, transition, cut and take** (no
T-bar, no stingers; fade to black is the program's) and **its own framing of every scene**: the
engine draws a scene at the mix's size from fractions of the frame, so each scene has a second
engine scene, the same layers placed for the tall frame. By default that is a **centre crop**
of the scene (the middle 9:16 of the program's frame: a layer cut where that window cuts it,
its crop narrowed by as much, one wholly outside it not drawn); an admin places layers by hand
per scene. Global layers keep their size in pixels (shrunk only to fit the width) and their
distance to the nearer top or bottom edge. Layers shown and hidden by operators follow in the
vertical framing. Its setting, transition and buses are kept in `machine/transept.json` and put
back at the engine's next start (without kept buses it starts on the program's scenes).

| Route | |
|---|---|
| `GET  /api/v1/transept/vertical` | `VerticalStatus` |
| `PUT  /api/v1/transept/vertical` | `PutTranseptVertical {enabled, mode?}` (admins, audited `transept.vertical`; `mode` absent: as it is; a new mode makes it again) → `VerticalStatus`; `409` while anything streams or records and it would change (the format lock) |
| `PUT  /api/v1/transept/vertical/transition` | `TranseptTransition` (operators, audited), checked as the program's → `TranseptTransition` |
| `POST /api/v1/transept/vertical/preview`, `…/program` | `PutBus {scene}` (operators): the scene's vertical framing on that bus → `VerticalStatus`; `404` no such scene, `409` not made |
| `POST /api/v1/transept/vertical/cut`, `…/take` | (operators) swap at once, or run its transition → `VerticalStatus`; `409` not made |
| `PUT  /api/v1/transept/scenes/{id}/vertical` | `PutVerticalFraming {layers?}` (operators: it is the scene's; audited `transept.scene.vertical`): the layers placed by hand, the others centre-cropped (absent or empty: all) → `TranseptScene`; a camera's own scene too; `400` with `field` (`layers[n].layer`: not a layer of the scene or listed twice, `layers[n].rect`, `layers[n].crop`) |

`VerticalStatus {enabled, mode, running, problem?, width, height, transition, switcher?}` is also
`TranseptStatus.vertical` (in `transeptChanged`): `running` while it is made, `problem` why not
while enabled (a vertical or square program, the engine refused), `switcher` its buses as a
`SwitcherStatus` (scene IDs; `ftb` always off) while made. A scene's hand placings are
`TranseptScene.vertical?: VerticalFrame[]`, each `{layer, rect: [x, y, w, h] (fractions of the
tall frame; x, y in −4–4, w, h over 0 and at most 4), crop: [x0, y0, x1, y1] (fractions of the
layer's source, x1 past x0, y1 past y0)}`; a layer removed from the scene loses its placing.
Program sizes now include `1080x1920` (vertical) and `1080x1080` (square).

### Stream mix

<a id="transept-sound"></a>Capability `transeptSound`. The **sound of the streams and the
program's recordings** is a simple mix made in the server: a list of sources, each with a
fader, mute and solo, and a master. The room's mix (Vesper's sound card) isn't affected. A full
mixer (EQ, dynamics, routing) comes later with Vesper Cantor.

Sources (`TranseptSoundKind`): `vesper`, Vesper's own show sound (the program audio bus as
the room hears it, before its sound card: videos, audio cues, audio inputs; usually what a
church streams); `camera` and `input`, a camera's or a network input's embedded sound
(`target`: its ID; at most 7 of them carry sound); `card`, a sound card input of the box
(`device` from `GET /api/v1/audio-input-devices`, absent the default; `firstChannel` and the
next as left and right; at most one). A card that one of Vesper's audio inputs keeps open may
not open twice. The mix starts with `vesper` at 0 dB.

Reads need any paired client. Faders, mutes and solos need an **operator** (not audited);
which sources are in the mix an **admin** (audited as `transept.sound.sources`).

| Route | |
|---|---|
| `GET   /api/v1/transept/sound` | `TranseptStreamMix {sources, masterDb, masterMuted, outputLimiter}` |
| `PUT   /api/v1/transept/sound/sources` | `{sources: [{kind, target?, device?, firstChannel}]}` (admins), in order, at most 8, each once → `TranseptStreamMix`; a source already in the mix keeps its level, mute and solo; `400` with the field |
| `PATCH /api/v1/transept/sound/sources/{id}` | `{levelDb?, muted?, solo?}` (operators) → `TranseptStreamMix`; `404` no such source |
| `PATCH /api/v1/transept/sound/master` | `{levelDb?, muted?}` (operators) → `TranseptStreamMix`; `400` with `solo` |
| `PUT   /api/v1/transept/sound/output-limiter` | `OutputLimiter {on, ceilingDb}` (admins) → `TranseptStreamMix`; `400` a ceiling not −24 to 0 dBFS |

`TranseptSoundSource {id, kind, target?, device?, firstChannel, levelDb, muted, solo,
problem?}`: `id` is `vesper`, `card`, `camera:<id>` or `input:<id>`; `levelDb` −60 (silent) to
+12, clamped; `muted` takes it out of the stream (its meter still moves); `solo` is for
**monitoring only** (the monitor hears the soloed sources, or the stream mix when none is;
the stream never changes); `problem` (status only) says why it carries no sound now (Transept
isn't running, the camera or input was removed, more than 7). The mix is in the status
(`TranseptStatus.streamMix`, so `transeptChanged` carries changes) and kept in
`machine/transept.json` (settings backups carry it).

`outputLimiter` is a limiter on the sound of Transept's **own outputs on the network** (the
engine's `last_stage`: no louder than the ceiling, and 1 ms later). It is off until an admin
turns it on, though the engine has it on by default: Vesper sets it at every start. Streams and
recordings carry the stream mix, which it doesn't touch.

How: the engine's multi-track sound tap gives, every program frame, the card (as the engine's
own stream sound) and each camera's and input's own sound lined up with the program; Vesper's
bus is queued 20–150 ms ahead and taken a frame at a time. Each source × its fader (ramped over
the frame), unless muted, summed, × the master, goes to the program's gateway as the sound of
every stream and the recording; the program's pictures go without the engine's own sound. ISO
recordings keep each camera's own sound. While the mix can't run (the engine refused its tap),
the streams carry the engine's own sound.

**Monitor (headphones).** `GET /api/v1/transept/sound/monitor` is a WebSocket for an
operator's headphones, signed in as the [preview video socket](#transept-video) is (`?token=`
or `Authorization`, a site session as `?session=`; operators and admins, a viewer `403`,
audited as `transept.monitor`; a key revoked while connected closes it with `4003`). While the
mix runs the server sends one binary message per program frame: a 16-byte little-endian header
(`TranseptMonitorHeader`: version `1`, flags with bit 0 set when the chunk is the soloed
sources, channels `2`, a reserved byte, the rate `u32` 48000, the chunk's first frame `u64`,
counted from the mix's start), then 16-bit little-endian PCM, interleaved. What it carries:
the **soloed sources** after their faders (muted ones too: a solo checks a source before it
goes into the stream), or the **stream mix** (after the master) when nothing is soloed. A
client too slow for it loses chunks (the frame count jumps); the client sends nothing but
pings. About 1.5 Mbit/s: meant for the LAN.

**Event.** `transeptSoundLevels {levels: [{id, peak, rms}]}`: each source's meter (after its
fader, before mute), then `master` (what the stream carries) and `monitor`, dBFS rounded to
whole dB over the last 100 ms (`-60`: silence). At most 10 a second, only while a level changes
and only while Transept runs. Not sent to `?stream=events` connections.

**Mixed in Cantor.** While [Vesper Cantor](#cantor)'s desk runs on the same server, the
stream's sound is the **desk's stream bus** (its dedicated stereo bus for the livestream: each
channel's `stream` send, on at 0 dB after its fader on a new desk) instead of the mix above;
when the desk stops (Cantor turned off, a restore, the server stopping) the mix above is back
at once. Either way the switch is a 100 ms crossfade, with no restart of anything. The status
then carries `streamMix.cantor` (`TranseptCantorMix`, status only):
`{channels: [{id: "desk:N", n, name, levelDb, muted}], masterDb, masterMuted, verticalBus}`:
the desk's channels on the desk (a stereo pair once, by its first channel), each with its send
into the stream bus (`levelDb` −60 at or under the floor, `muted` the send off), and the stream
bus's own fader as the master. The kept mix (`sources`, `masterDb`, `masterMuted`) stays as it
was for when Cantor stops, and admins may still change its sources.

The same routes move the desk then (operators, as on the desk): `PATCH …/sources/desk:N`
sets channel N's send into the stream bus (`levelDb` at or under −60 is off on the desk,
`muted` turns the send off); `PATCH …/master` the stream bus's fader and mute; a `solo` is
`409` (solos are the desk's); another source ID is `404`. Meters: `desk:N` (the channel after
its fader, from the desk's meters), `master` (the stream as taken from the desk) and `monitor`
(the stream: the headphones hear it, solos being the desk's). The vertical version takes the
stream bus too while it follows program; switched on its own (`separate`) it takes the desk
bus an admin chose:

| Route | |
|---|---|
| `PUT /api/v1/transept/sound/cantor-vertical-bus` | `PutTranseptCantorVerticalBus {bus}` (admins, audited as `transept.sound.cantorVerticalBus`): `main`, `aux:1`–`aux:16`, `group:1`–`group:8` or `matrix:1`–`matrix:8`; `null` the default `matrix:1` → `TranseptStreamMix` (kept as `cantorVerticalBus`); `400` with `bus` for anything else |

How: the desk's own output is tapped in the server (no network hop, no IDN Node needed): each
bus taken is found on two desk outputs by the output patch (the stream bus is `bus:84`/`bus:85`)
or, when no output carries it, put on the two free outputs nearest the top (as the engine's
`switcher_feed` does), and queued like Vesper's sound. With the machine's IDN Node the switcher's
outputs with sound (the program, Preview, the monitor) also come onto free desk inputs by
themselves (the engine's `switcher_inputs`; Cantor's `PATCH` takes `switcher_inputs` and
`switcher_input`, admins).

### Preview video

<a id="transept-video"></a>`GET /api/v1/transept/video` (capability `transeptVideo`) is a
**WebSocket of its own** beside `/api/v1/ws`, on the same port and TLS with the same sign-in
(`?token=<key>` or `Authorization: Bearer`), so a 100–200 KB keyframe never queues a cut or an
event behind it. A site session (with access `users`, the signed-in user's role) comes as
`?session=<session token>`, since a browser's WebSocket can't send headers, or as the
`X-Vesper-Session` header; neither is logged. It is for **operators and admins**: a viewer
is refused `403` before the upgrade (audited as `transept.video`), an unpaired client `401`; a
key revoked while connected closes it with `4003`. The server pings it like `/ws` and drops a
client that stops answering. Design and measurements: `docs/TRANSEPT-PLAN.md`, "Preview video
in the app".

The client sends JSON text messages (`TranseptVideoRequest`):

| Message | |
|---|---|
| `{"type": "subscribe", "streams": ["program", "preview", "inputs", "vertProgram", "vertPreview"], "format"?: "h264" \| "jpeg" \| "idn"}` | starts those streams (others stay as they are) in that format (`h264` when absent); a stream subscribed again switches to the format given |
| `{"type": "unsubscribe", "streams": [...]}` | stops them |

`program` is the engine's program, `preview` the scene on preview (following it when preview
changes), `inputs` the engine's multiview (960 × 540: preview and program across the top, every
camera and scene below, at most 15 pictures a second), which the client crops into tiles.
`vertProgram` and `vertPreview` (capability `transeptVertical`) are the vertical version's
program and the vertical framing of the scene on its preview (1080 × 1920); while it isn't made
they say `the vertical version is off`. While
Transept is off each stream says so (`streamError`). When a stream's pictures stop after it had
some, every subscriber is told why, once per reason (`streamError`: `Transept was turned off`,
`the engine is restarting`, `the engine stopped: <problem>`, `the server is stopping`, or for
`preview` `nothing is on preview`; a client subscribing meanwhile gets it too); when they come back
the stream's `stream` message is sent again (a new `generation` when the engine started again)
followed by a keyframe. The server answers
with text messages (`TranseptVideoMessage`) and binary pictures:

| Message | |
|---|---|
| `{"type": "stream", "stream", "generation", "codec", "width", "height", "fps"}` | what the stream's pictures are from here on, sent before its first picture after each subscribe and each new generation; `codec` is `avc1.` plus the SPS's profile, constraint flags and level in hex (e.g. `avc1.4D401F`, what WebCodecs' `VideoDecoder.configure` takes), or `jpeg`. A new `generation` (size, rate or layout changed, the engine started again) or `codec` means configuring the decoder again |
| `{"type": "streamError", "stream", "message", "code"?}` | the stream has no pictures for now and why: no picture source (Transept isn't running), its pictures stopped (above), or no H.264 encoder opened on this machine (`code: "noEncoder"`: the `jpeg` format still works, and the app subscribes in it). A `stream` message and a keyframe come with its pictures when they do |
| `{"type": "error", "message"}` | a message that couldn't be read |

Each binary message is a 24-byte little-endian header (`TranseptVideoHeader`;
`TRANSEPT_VIDEO_HEADER_LEN` in the bindings) and one picture:

```text
offset  size  field
     0     1  header version (1)
     1     1  stream: 0 program, 1 preview, 2 inputs, 3 vertProgram, 4 vertPreview
     2     1  flags: bit 0 keyframe (IDR; every JPEG), bit 1 discontinuity (frames of this
              stream were dropped for this client before this one)
     3     1  reserved (0)
     4     4  generation, u32 (the stream's last `stream` message's)
     8     8  frame sequence, u64 (one more per encoded frame of the stream)
    16     8  the engine's frame time in µs, u64 (for a latency readout)
    24     …  one H.264 access unit in Annex B (start codes), or one JPEG
```

- **H.264:** no B-frames, low-latency settings, a steady bit rate (3.5 Mb/s at 720p30, scaled
  by pixels a second, 0.5–12 Mb/s), a keyframe at least every 2 s and one forced on the next
  frame when a client subscribes or resumes after a drop (at most one per 250 ms), so a
  subscriber's first picture is a keyframe within a frame or two. **SPS and PPS precede every
  IDR**, so any keyframe starts a decoder (WebCodecs without a `description`). Encoded by the
  machine's GPU (VA-API on Linux; NVENC, Quick Sync or AMF on Windows) through the system
  FFmpeg, else OpenH264 on the CPU; libx264 is never used. The profile is the encoder's (the
  codec string says which).
- **JPEG** (`format: "jpeg"`, for a client without an H.264 decoder): every picture a keyframe,
  at most 15 a second.
- **One encode per stream and format** is shared by every subscriber; nothing is encoded while a
  stream has none.
- **Slow clients:** a client whose queue holds 3 pictures of a stream gets none of that stream
  until its next keyframe (forced at once), which carries the discontinuity flag. The queue
  never grows.

#### Previews as IDN media

<a id="transept-idn-media"></a>With capability `transeptIdnMedia`, `program`, `preview` and
`inputs` subscribed with `"format": "idn"` get **no pictures on the socket**: each is answered
with `{"type": "idnSource", "stream", "source", "port"?}` (`TranseptVideoMessage::IdnSource`),
the switcher engine's IDN source to receive it from (through the PC's IDN Node, with the site's
encryption; on the server's own machine from the output's shared memory), or with a
`streamError` saying why there is none (`Transept is off`, `the engine is starting`, `nothing
is on program yet`, …; the vertical streams: not offered so). The sources are the engine's
outputs: `HOST (Transept)` (the program, announced while there is a scene), `HOST (Transept
Preview)` (the preview bus, sent from the engine's start) and `HOST (Transept Multiview)`
(the multiview, 1920 × 1080 at about 15 pictures a second, sent **only while a client holds it**:
from its `idn` subscribe until it unsubscribes, subscribes it in another format or closes the
socket). A source that goes away while held (Transept turned off, its engine stopped or started
again, the program taken off the lists) is let go within a second and told as a `streamError`
for that stream: the client subscribes it as `idn` again (the app every 3 s). `port` is the source's port on the server's machine. IDN encodes an output only for its
receivers, at the size each asks for (`InputConfig::max_size`; equal sizes share one encode), so
a receiver's size is the preview profile: the Transept app asks 960 × 540 for Program and
Preview and 1280 × 720 for the multiview. The vertical streams, meters and everything else stay
on the sockets. The Transept app falls back to `h264` or `jpeg` by itself when it has no IDN Node
or a source fails (`docs/TRANSEPT-PLAN.md`, "Previews as IDN media").

## Cantor

<a id="cantor"></a>**Vesper Cantor**, the mixing desk (capability `cantor`; `docs/CANTOR-PLAN.md`).
Its engine, IDN's mixing desk (`idn-mixer`), runs inside the Vesper server while the box's Cantor
setting is on: 32 input channels, 64 desk inputs, 48 kHz, blocks of 64 samples (Config may
choose 32, 128 or 256: `PUT` with `block`); a main bus, 16
aux buses, 8 groups, 8 matrix mixes, 8 FX buses, 16 DCAs, 8 mute groups, a stream bus and a
monitor (headphones) bus. With the machine's IDN Node its inputs come from the site's routing
matrix (route transmitters to `HOST (Cantor)`) and its buses go out as the IDN source
`HOST (Cantor)`. **Vesper's own sound** (the program audio bus, as the room hears it) is fed into
the desk on desk inputs 63–64; a new desk plays them on the stereo pair "Vesper", channels
31–32 (any channel may take those inputs later).

**Kept:** the setting, each snapshot's recall fade and Config's settings (the wedges, the custom
fader layers, the block size, what a recall takes and its default fade) in
`<data>/machine/cantor.json`; the desk
itself (its settings, snapshots, channel presets) in the engine's own files in
`<data>/machine/cantor/`. Both are one settings-backup item (key `machine/cantor.json`, kind
`cantor`; the desk's files bundled under `desk`); restoring it stops the desk, puts the desk's
files back and starts it again.

| Route | |
|---|---|
| `GET   /api/v1/cantor` | `CantorState {status, desk, busSources, deskFrames}`: Vesper's `CantorStatus`, the desk's state as the engine reports it (`desk` is null while it doesn't run), each desk bus's two sources in the engine's output patch (`busSources`: `{"main": ["bus:0", "bus:1"], "aux:3": […], "group:N", "matrix:N", "fx:N", "stream", "headphones"}`) and the desk's own clock, read with `desk` (`deskFrames`: samples it has run since it started, at 48 kHz: IDN's `samples_run`; it falls behind the wall clock when blocks run late, and recordings and the soundcheck's `position` go by it) |
| `PUT   /api/v1/cantor` | `PutCantor {enabled, block?, confirm?}` (admins, audited `cantor.settings`) → `CantorState`. The service's switch: turned off while in use it is `409 liveShow` without `confirm: true`. `block` (32, 64, 128 or 256, `CANTOR_BLOCKS`; else `400`): the samples a block the desk starts with, kept; a running desk given another one is stopped and started again with it (a moment of silence: Config's "Apply & restart audio") |
| `GET   /api/v1/cantor/sources` | `CantorSources {site, sources, receiver, inputs, routes, problem?}`, read from the engine's routing data (`Console::routing()`): the network's sources by their names as given and this machine's transmitters as `machine (name)` (`CantorSource {name, channels (0: not known), machine, device?, kind?, channelNames}`, device and channel names as this machine's IDN Node heard them from the site; the desk's own transmitter and endpoints left out); the desk's own receiver (`receiver`, the engine's `desk.receiver`), its channels (`inputs`) and the routes onto it (`CantorRoute {input (from 1), source, sourceChannel (from 0)}`): a desk input below `inputs` with no route is free. `problem` (and nothing listed) while the desk doesn't run or without an IDN Node on this machine. Config's "Sources found on IDN": Add routes a source's channels onto free desk inputs with the engine's `route {receiver: <receiver>, changes: [{ch, tx, tx_ch}]}` (`ch`, `tx_ch` from 0), Take off sends the same inputs without `tx` (cleared). The desk routes only onto its own receiver (and its own transmitter onto another receiver on this machine); other routes are refused by the engine |
| `PATCH /api/v1/cantor` | `PatchCantor {commands: [{cmd, body}]}` (1–64; the role the commands need) → `CantorState`. Run in order; a refused one is skipped and the rest still run (a batch holds unrelated controls' changes); any refusal is a `400` saying each one (`command N (cmd): why`, joined by `; `). `409` while Cantor is off, `503` while its desk doesn't run |
| `GET   /api/v1/cantor/plugins[?rescan=1]` | the CLAP/VST3 plugins on the server (`key`, `name`, `vendor`, `format`); a rescan: admins |
| `GET   /api/v1/cantor/plugin-params?channel=N&index=I` (or `bus=B`, or `fx=K` for FX bus K's plugin effect) | a plugin's parameters (`id`, `name`, `min`, `max`, `default`, `value`, `text`) |
| `GET   /api/v1/cantor/meters` | WebSocket (operators; a paired key or `?session=` as the Transept sockets): binary meter frames |
| `GET   /api/v1/cantor/headphones` | WebSocket (operators, the same sign-in): the desk's headphone bus for the engineer's PC, as Transept's monitor chunks; `?format=idn`: where the bus is as IDN media instead ([below](#cantor-idn-headphones)) |
| `GET   /api/v1/cantor/talkback` | WebSocket (operators, the same sign-in): the engineer's talkback microphone up from the PC, and talk on/off as text; one PC at a time (`409` while another one is connected or Cantor is off) |
| `GET   /api/v1/cantor/voice` | `CantorVoice` (as `GET /api/v1/cantor`): the site's phones as the desk has them, and their talkback channel ([Phones](#cantor-phones)) |
| `PUT   /api/v1/cantor/voice/setup` | `PutCantorVoiceSetup {channel?, latency?, deskChannel?}` (admins) → `CantorVoice` |
| `PUT   /api/v1/cantor/voice/sends` | `PutCantorVoiceSends {aux, main, stream, confirm?}` (operators) → `CantorVoice`; turning `main` or `stream` on without `confirm` is a `409` |
| `PATCH /api/v1/cantor/voice/devices/{id}` | `PatchCantorVoiceDevice {muted?, mixes?, packs?}` (operators; `mixes` for a browser, or a bus in `packs` that isn't marked as one, `400`) → `CantorVoice`; the phones themselves are the site's (`/api/v1/phones…`, [The site's phones](#site-phones)) |
| `GET   /api/v1/cantor/recordings` | `CantorRecordings {recordings, library, problem?}` (operators): the recording in progress first (`growing`), then the desk's; each `{name, title, place: library\|folder, started?, seconds, bytes?, tracks: [{channel, name}], growing, peaks, libraryId?, transcripts}` (`transcripts`: the languages it, or a track of it, has a [transcript](#transcripts-of-recordings) in); `library`: new recordings go to the Codex's media library (one item of kind `recording`, never in `/codex/library`) |
| `PATCH /api/v1/cantor/recordings/{name}` | `PatchCantorRecording {title}` (operators, audited `cantor.recording.rename`) → `CantorRecordings` |
| `DELETE /api/v1/cantor/recordings/{name}` | (operators, audited `cantor.recording.delete`; the app confirms first) → `CantorRecordings` |
| `GET   /api/v1/cantor/peaks?recording=R[&track=N][&points=P]` | `CantorPeaks {rate, level, frames, growing, min, max}` (operators): the recording's waveform, about `points` pairs (default 1000, at most `CANTOR_MAX_PEAK_POINTS`), the track of desk channel `N` or every track folded |
| `POST  /api/v1/cantor/markers` | `PostCantorMarker {name?, color?, agoMs?}` (operators) a marker in the recording being made, `agoMs` (≤ 10000) back from now → `CantorMarker {id, at, name, color?, kind?, by?}`; not recording `409` |
| `POST  /api/v1/cantor/recordings/{name}/markers` | `CantorMarkerChange {at, name?, color?}` (operators) → `CantorRecordings`; `at` past the end `400` |
| `PATCH /api/v1/cantor/recordings/{name}/markers/{id}` | `CantorMarkerChange {at?, name?, color?}` (operators; `name ""` gives it back its number, `color ""` clears) → `CantorRecordings` |
| `DELETE /api/v1/cantor/recordings/{name}/markers/{id}` | (operators) → `CantorRecordings` |
| `GET   /api/v1/cantor/surfaces` | `CantorSurfaces {rev, mackie: {port?, connected, problem?}, osc: {on, port, allow, listening?, problem?, clients, refused}, midiInputs, midiOutputs, midiProblem?, running}` (admins): the desk's control surfaces as set and running; `rev` changes with every change of the setting |
| `PUT   /api/v1/cantor/surfaces` | `PutCantorSurfaces {rev?, mackie?, osc?: {port, allow}}` (admins, audited `cantor.surfaces`): both as wanted (absent: off), applied to the running desk → `CantorSurfaces`; an OSC port under 1024, no address or more than `CANTOR_MAX_OSC_ALLOW`, or one that isn't an IP address `400`; `rev` (a read's) given and the setting changed since `409`. Both are full control of the desk on the LAN with no sign-in (IDN's), OSC limited to the allow list's senders (OSC has no password, so it is never on without one) |

**Warnings** in `CantorStatus` (each change sends `cantorChanged` and grows `configVersion`):

- `recordingStopped` (`CantorRecordingStopped {id, recording, started, atMs, why, freeBytes?,
  keptSeconds?}`): the last recording that stopped by itself (the disk full or gone, a write
  error), or that the desk couldn't start (`started: false`). Vesper closes a stopped recording at
  once, so its files are finished and another can start; `keptSeconds`, how much of it can be
  played (it may be about 2 seconds short), comes a moment later. It stays, also across a restart of the server, until an operator
  puts it aside (`recording_stopped_dismiss {id}`, taken while the desk doesn't run too) or a
  recording runs again. A stop somebody asked for is never here. Every client also gets a `notice`
  (level `error`, key `cantorRecording`) when a recording stopped by itself.
- `restarted` (`CantorRestarted {id, atMs, recording?: {before, now?}, stopped}`): the desk ended by
  itself (a crash, a power cut of under 5 minutes) while it recorded or played something, and runs
  again. `recording.before` was cut off (it keeps all but about its last two seconds); the same
  channels go on as `recording.now` (absent: it couldn't be started, and `recordingStopped` says
  why). `stopped`: what else ran (`soundcheck`, `player`, `export`), none of it started again. Talk
  and every solo are off after any start of the desk. It stays until an operator puts it aside (the
  same `recording_stopped_dismiss {id}`); every client also gets a `notice` (key
  `cantorRecording`).

**While the desk program is away** (it crashed and is being started again), `GET /api/v1/cantor`
answers with `running: false`, a null `desk` and the reason in `status.problem`, and `cantorChanged`
says the same; every other request under `/api/v1/cantor` is `503`, and its sockets close: open them
again until they stay.
- `problems` (`CantorProblem[]`, by `kind`): what is wrong on the desk now, gone when it is over:
  `notSaved {file, error}` (a file of the desk's own couldn't be written), `pluginFailed {strip,
  plugin?, error}` (`strip` in the desk's words: `channel 3`, `aux 2`, `fx 4`, `main`; empty when
  it names none; a strip goes on without the plugin that failed, and without all of its plugins when
  loading that one crashed or never ended; the desk doesn't tell which), `recordingTrouble
  {recording, error}` (the recording goes on, part of it may not be on the disk) and `diskLow {recording, freeBytes?}` (the disk of the recording being made is
  getting full: under 5 GB or a twentieth free; the desk tells it only while it records;
  `freeBytes` is rounded down), `recordingLate {recording}` (the disk can't keep up with the
  recording, told before any of it is lost: the desk state's `record` has `lag_s` and
  `dropped_blocks`), `sound {problem, error}` (`sound_missing`, `source_clock_wrong`,
  `clock_here_wrong`, `clock_restarted`, `realtime_refused` or `plugins_late`, in the desk's
  words), and `waitingForNode {nodeHere}` (the desk started before this
  machine's IDN Node was there: its network outputs take no receiver, since they would be
  unencrypted, while its sound cards work. Once the Node is there the
  desk opens them by itself within seconds, nothing interrupted; `nodeHere`: the Node is there but
  the desk couldn't take all of it yet, and tries again every minute).

**Commands** are the engine's own (see IDN's `idn-mixer` README for every field): `cmd` names it,
`body` is its body, settings as JSON merge patches (arrays merge element by element, `null`
keeps one: `"eq": [null, {"gain": 3}]` changes band 2 alone). Channels and buses count from 1.

- **Operators** (mix): `channel`, `channels` (faders, mutes, pans, solos, processing, sends,
  DCA and mute-group membership), `send`, `bus`, `group`, `matrix`, `fx` (levels, processing,
  effects, GEQ), `dca`, `mute_group`, `talkback`, `clear_solo`, `snapshot_recall`,
  `copy_channel`, `channel_reset`, `preset_save`, `preset_load`, `preset_delete`, `insert`,
  `plugin_set`, `loudness_reset`, `denoise_learn`, `preamp`, `identify_input`, `identify_receiver`, `iem_mix`
  (a musician's IEM mix: levels, master), and `desk` with `solo_afl` and/or `automix` alone
  (PFL or AFL; the auto-mix's switch).
  A plugin chain's strip (`insert`, `plugin_set`, `plugin-params`) is `{"channel": N}`,
  `{"bus": "main" | 1–16 | "stream" | "headphones"}`, `{"group": N}`, `{"matrix": N}` or
  `{"fx": K}` (an FX bus: sends → built-in effect → EQ / dynamics → plugins → fader; the host
  sets such plugins fully wet). An FX return goes into main unless `fx {"fx": K, "to_main":
  false}`, and into the aux buses by its sends `fx {"fx": K, "aux_sends": [null | {on, level}
  × 16]}` (after its fader: a reverb in a wedge or an in-ear mix); a matrix mix's sources are
  33 (main, aux 1–16, groups 1–8, FX 1–8). Any bus strip's loudness is metered once its
  `loudness` is on (`bus {"bus": 3 | "headphones", "loudness": true}`, likewise `group`,
  `matrix`, `fx`; off by default, a little CPU per metered bus; main and stream always, and
  `loudness` on them is refused with 400); `loudness_reset {}` starts every integrated
  reading again (main, stream and every metered bus). Any strip has noise suppression
  (`denoise`, `denoise_amount`, `denoise_kind`: `speech`, 20 ms late, or `low_delay`, about 5 ms);
  `denoise_learn {"channel": 3, "step": "start" | "stop" | "clear"}` (a strip named as a plugin
  chain's) learns the room for the `low_delay` kind: what is heard between start and stop, or
  forgets it; the desk's `strips` say which are `learned` and `learning`. A list of places longer than the desk
  has (`aux_sends`, `sends` 16; `fx_sends` 8; `sources` 33; `dca` 16; `mute_groups` 8; `eq`
  8; `geq.gains` 31; `talkback`'s `aux` 16) is refused with 400.
- **Admins** (set up): `desk` (desk-wide settings: the wait for the network `net_wait`
  `auto`/`ceiling`/`fixed` with `net_wait_ms`, output delays, duckers, the feedback detector's thresholds `feedback`,
  …; the engine's audio follows video, `afv` and a channel's `follows`, a channel for the ears
  only, `iem_only`, and the track player, `player_*`, aren't offered: a `400`, and Vesper turns
  the first two off on a desk or snapshot saved with them on; `last_stage` is a `400` too, set
  with `output_limiter` below, and `record_buffer_s`, which Vesper keeps at 15 s on every desk:
  how long a recording can wait for a slow disk), `output` (the output patch and
  an output's delay), `route`, `receiver_latency`, `endpoint_add`, `endpoint`,
  `endpoint_remove`, `switcher_feed`, `switcher_inputs`, `switcher_input`, `snapshot_save`,
  `snapshot_delete`, `snapshot_order`, `plugins_scan`, `iem_mix_add`,
  `iem_mix_delete`; a `channel` or `channels` patch that sets `source`, `input_b`, `use_b`,
  `failover`, `link` or `safe`, a bus patch that sets `safe`, and a `talkback` patch that sets
  its `channel`.
- **Operators, recording and soundcheck** (IDN's desk records and plays back; Vesper drives it):
  `record_start {channels?, name?}` (`channels`: desk channels, all when left out), `record_stop`,
  `soundcheck {name}` (a recording plays instead of the stage; no name ends it),
  `soundcheck_transport` (`play`, `pause`, `locate` with seconds, `loop` the whole on or off; the app's Stop is pause and locate 0), `soundcheck_live {n,
  live}` (desk channel `n` hears the stage again), `soundcheck_loop {from, to, speed}` (0.5–1.5×,
  pitch kept; `null` lets go), `snapshot_from_recording {recording, name, end?, include_iem?}` (a
  new snapshot of the desk as recorded; a name the desk keeps already is a `400`: it never saves
  over one), `peaks_make`. `record_start` during a soundcheck and `soundcheck` while recording are
  a `409`. Markers are the routes above (`record_marker` and `marker_*` aren't commands);
  `recording_move` and the offline desk aren't offered.
- **Admins, Cantor Live 3:** Vesper's own `auto_markers {on}` (`CantorStatus.autoMarkers`): markers
  dropped by the show.
- **Operators, Cantor Live 2:** the auto-mix (`desk {automix}`; a channel's `automix` and
  `automix_weight`, −12 to +12 dB: it shares the level between open speech microphones);
  a bus strip's `feedback` (`off`, `detect`, `notch`; IDN: aux buses `detect`)
  and `feedback_clear {}` or `{bus | group | matrix | fx}` (its notches lifted, its rings
  ended); `starter {name}` (one of the state's `starters`; another is a `400`): the desk as it
  was is saved first as the snapshot `Before <name>` (numbered `(2)`, … when taken; `409` when
  the desk keeps `CANTOR_MAX_SNAPSHOTS` already), then the starter replaces the layout (the app
  asks first). `CantorStatus` carries `offerStarters` (a new desk, until a starter is applied or
  `starters_dismiss {}` puts the offer aside) and `feedback` (`CantorFeedback {bus, name, mode, rings
  (Hz, to 10 Hz), notches: [{hz, depthDb}]}` for each bus ringing or holding notches; looked at
  every half second, so `cantorChanged` follows a ring within about 0.5 s). `behind`
  (`CantorBehind {now, count, lastMs, worstMs, totalMs, thresholdMs, sinceMs, last?}`, absent
  until the desk first fell behind since it started): the desk falling behind real time (a
  block starting more than `thresholdMs`, IDN's `behind_ms`, 5 ms, after it was due). It
  changes on IDN's `behind` events only: once when a time behind starts (`now: true`, the
  figures then) and once when the desk has stayed on time for a second (`now: false`, `last`:
  `CantorBehindEpisode {times, lastedMs, worstMs, endedMs}`), so `cantorChanged` comes once
  each, never per block. Cantor | Live shows "Desk running behind — X ms" while `now`.
- **Vesper's own:** `snapshot_fade {name, fade_s}` (admins): the snapshot's recall fade, 0–10 s
  (`null`: the default 0.2 s again), for a snapshot the desk keeps (another name is a `400`). `snapshot_save` takes an optional `fade_s` too. A
  `snapshot_recall` without `fade_s` uses the snapshot's kept fade. Deleting a snapshot forgets
  its fade.
- **Limits (the engine's):** at most 256 snapshots and 256 channel presets
  (`CANTOR_MAX_SNAPSHOTS`), a new name at most 64 characters (`CANTOR_MAX_SNAPSHOT_NAME`);
  saving over a kept one is always allowed. `snapshot_save` and `preset_save` past them are a
  `400` saying so in words.
- **Vesper's own, talkback:** `talk {on?, wedges?, in_ears?, room?, devices?, dim_db?, iem_db?,
  iem_dim_db?}` (operators): talking on or off and where it goes, each destination given set:
  the wedges (the aux buses `wedges` names; the other aux buses off), the in-ears (every in-ear
  mix), `devices` (the in-ear mixes these phones listen to now, their ids; a `409` names those
  that listen to none: the others are still talked to) and the room (main). The in-ears are the
  desk's own talkback into those mixes (`to_iem`, `iem_mixes`): heard over each reached
  musician's mix at `iem_db` (−40 to +10, default 0) whatever they set, the rest of their mix
  down by `iem_dim_db` (−40 to 0, default −10); the mixes themselves never change. The
  PA dimmed by `dim_db` (−40 to 0) while talking (`room: false` always sets no dim). `wedges {aux: [2, 4]}` (admins): which aux
  buses (1–16) are the stage's wedges, kept in `cantor.json` (`CantorStatus.wedges`).
  `packs {aux: [3, 5]}` (operators): which aux buses feed [in-ear packs](#in-ear-packs)
  (`CantorStatus.packs`), kept there too.
  `talkback_channel {n}` (admins): the channel the PC's microphone plays on (0: none); it is
  named "Talkback", takes desk input 62 (`CantorStatus.talkbackInput`), is shown and muted
  (talkback takes it before its mute), and becomes the engine's talkback channel; the channel
  before it is put back (its name and input cleared, muted). Refused (`400`): channels 31–32
  (the stereo pair "Vesper") and the second channel of a linked pair. Talk is never kept
  across a desk's start: the desk is stopped with talk off, and starts with it off unless a PC
  is talking.
- **Vesper's own, Config** (admins; kept in `cantor.json`, shown in `CantorStatus`):
  `layers {layers: [{name, strips}]}` the custom fader layers, the whole list (at most 16, a
  name 1–32 characters, 1–64 strips each: a channel number or `"dca:N"`, each once;
  `CantorStatus.layers`, which the Console shows beside its own layers); `recall_defaults
  {scope?: {channels, buses, outputs}, fade_s?}` what a `snapshot_recall` naming no `scope`
  takes (`CantorStatus.recallScope`, all three by default) and the fade of a snapshot that
  keeps none (`CantorStatus.defaultFadeS`, 0–10 s; `null`: 0.2 s again); `output_limiter {on?,
  ceiling_db?}` the limiter on every desk output (`CantorStatus.outputLimiter {on, ceilingDb}`;
  the ceiling −24 to 0 dBFS, −1 by default): it stops the outputs from clipping and makes them
  all 1 ms later. Off until an admin turns it on: Vesper sets the engine's `last_stage` by this
  at every start of the desk and whenever the desk has it otherwise, so a new, old, reset or
  restored desk is as set here. Each change of
  Vesper's own settings (these, `wedges`, `packs`, the snapshots' fades) moves
  `CantorStatus.configVersion` (not the desk's `version`): a read is newer than another by
  (`version`, `configVersion`).
- **The wait for the network and what plugins cost** are in the desk's state, as the engine gives
  them. `net_wait` `auto` (the default) waits as long as each network source needs, `ceiling` the
  same but never longer than `net_wait_ms` (0–1000), `fixed` always that long. Where a wait set
  so is too short, that source in `lanes` has `wait_set_ms` and `wait_needs_ms`. `plugins_load_pct`
  is all plugins together in % of a block's time; `plugins.strips` has each plugin's `block_us`
  (mean), `block_worst_us` and `over_share` (blocks it alone took too much of). These figures
  change without the desk's `version` moving: read the state again while they show (Cantor |
  Live: every 2 s).
- **Lists of ids** are checked before the engine sees them (`400` in words): `channels`' `n`
  at most 32 channels, an endpoint's `outputs` at most 64, `snapshot_order`'s `names` at most
  256 and `route`'s `changes` at most 64, each given once.
- **Routing** (Cantor's Routing page) uses the engine's commands: a channel's input is
  `channel {n, source}`, its place in the in-ear flow `channel {n, iem}`; a named output is an
  `endpoint_add {name, outputs}` (its own IDN output `HOST (Cantor <name>)`; the page puts a
  bus on free desk outputs of the endpoint's own, so its delay is its own, sharing the outputs
  already carrying it, and saying so, only when none are free), whose desk
  outputs carry buses by the output patch (`output {out, source: "bus:J"}`, `busSources` saying
  which `bus:J` each bus is) and are delayed by `output {out, delay}` (0–500 ms); who listens
  is the state's `listeners` (`{"desk": […], "<endpoint id>": [{name, kind, transport}]}`).
- **Not through Vesper:** the desk's lock, user buttons, recording and soundcheck,
  `channel_count`, `restart`, `latency_test` and plugin windows. Any other name is `400`.

```json
{"commands": [
  {"cmd": "channel", "body": {"n": 3, "fader": -6, "mute": false}},
  {"cmd": "snapshot_recall", "body": {"name": "Sunday"}}
]}
```

**Event:** `cantorChanged {cantor: CantorStatus}` when the setting, the engine or anything on
the desk changed (`version` grows with every change of the desk), at most 10 a second; read the
desk again with `GET /api/v1/cantor`.

**Meters socket.** About 20 binary frames a second while the desk runs (none while it doesn't):

```text
offset  size  field
     0     4  "CMTR"
     4     1  version (1)
     5     1  sections
     6     2  reserved (0)
     8     8  sequence, u64 LE (a jump: frames were skipped)
    16     …  sections, each: name length u8, name (UTF-8), rows u16 LE, cols u8,
              then rows × cols values, i16 LE, tenths of a dB (-1440: off)
```

The sections are the engine's meters, read from its typed view (`Console::meters_view()`):
`ch`: per channel `[in peak, in RMS, out peak, out RMS, gate GR, comp GR, limiter GR, de-esser
GR]`; `auto`: one row, per channel, what automix and the duckers do to it (dB);
`out`: per internal bus channel `[peak, RMS]`; `bus_gr`: per bus place `[comp GR, limiter
GR]`; `late`: one row, per input channel, a linked pair's on its first; `bus_late`: one row, per
bus place; `bus_lufs`: per bus place the loudness `[momentary, short-term, integrated]` LUFS,
-1440 (off) where the bus isn't metered (main and stream always; another bus once its `loudness`
is on). The bus places of `bus_gr`, `bus_late` and `bus_lufs` are 43: 0 main, 1–16 aux, 17–24
groups, 25–32 matrix, 33–40 FX, 41 stream, 42 headphones (the main mix's loudness is place 0,
the stream bus's place 41). `late` and `bus_late` are running counts
of blocks whose plugins didn't finish in time (passed on dry; on an FX bus, the plain sends) since
the desk started: a frame carries each as `count % CANTOR_METERS_COUNT_WRAP` (3000), never clamped,
so a client warns while a count grows (changes), never on non-zero alone. Plus `rta` (one row of 120 bands, 20 Hz–20 kHz) when the client
asked for a channel's spectrum by sending the text `{"rta": N}` (`{"rta": null}` stops it).
`protocol::cantor::decode_meters` reads a frame.

<a id="cantor-phones"></a>
### Cantor ▸ Phones

The musicians' phones talk to the sound desk over **IDN Voice** (the site's Voice, in the Site
Manager this server hosts) and listen to their in-ear mixes on the desk, through the server's
**phones' port**. No phone app exists yet; the desk side is complete, and IDN's in-ear receiver
(`idn_iem::receiver`, which the app will embed; `idn iem listen` on a computer) works against it.

- **The phones are the site's** ([The site's phones](#site-phones)): it pairs, names, archives,
  dates and removes them. The desk keeps what is its own, per phone id: the mixes it may use and
  whether its talk is off (`PATCH …/voice/devices/{id} {muted?, mixes?}`, operators). It hears of
  every change of the phones at once: an archived phone leaves the talkback channel and has its
  mixes and its mute as before when it comes back; a removed one is forgotten.
- **The talkback channel** (admins: `PUT …/voice/setup`): one IDN Voice channel (`kind: walkie`,
  `talkback: true`, `access: auth`, its `latency` `standard`, `low` or `datagram`), default
  name "Talkback". Its sound reaches the network as the IDN source `HOST (Voice NAME)`, routed
  onto a desk input on Routing like any source; `deskChannel` is the desk channel that plays
  it (named "Phone talkback" when chosen, and set off the main mix, the stream, the groups and
  the FX buses, recall-safe). Heard in
  the engineer's headphones by soloing that channel (the desk has no send into its headphone
  bus); sent to aux buses as asked (`…/voice/sends`); the main mix and the stream only with
  `confirm` (the app warns first; the confirmed choice is kept by Vesper and put back after a
  snapshot recall or a starter and at the desk's start, and forgotten when another desk channel
  is chosen). No plain desk command may let that channel reach them (`400`): `channel` /
  `channels` turning on `main`, `stream`, a group or an FX send (on it or its linked partner),
  `link` that would pair it under another channel's settings, `send` to the stream, and
  `copy_channel`, `channel_reset` or `preset_load` onto it.
- **In IDN Voice** a phone is its own name in the site, `phone:<id>`: the channel's
  `allow` list carries `{"user": "phone:<id>", "talk": !muted}` per paired phone. Muting flips
  `talk` (the entry is never taken out); an archived or removed phone's entry goes, and the site
  withdraws its tokens (IDN Voice ends its session within 5 s). Why not IDN Voice's
  own handsets (and so not their talk switch, reinstating or expiry): IDN's phone side
  (`idn_iem::talkback`, Android's `IdnIemTalkback`) signs in to Voice with an `app:voice` site
  token only, and the desk's `iem:` tokens are site tokens, which IDN never issues under a
  handset's name.
- **What a phone gets of the desk** is its session's `desk` (`PhoneDesk`): `running`, the
  talkback `channel`, `muted`, `mixes` (`{mix, name}`) and **one desk token for every mix it may
  use** (`iemToken`, scope `iem:<mix>,<mix>,…` in the operator's order, at most 64; absent while
  it may use none): the receiver plays the first and switches to another of them
  without reconnecting (`Receiver::set_mix`), and is refused any other. Taking a mix away
  withdraws the phone's tokens; it asks for a session again. A mix id with a comma or a space
  can't be allowed (`400`). `receiver` (`PhoneReceiver {address, port, machine, udpPort,
  multicast}`, absent until the phones' port is up and the desk is a
  member of the site: ask again) is what the in-ear receiver connects with: `desk` = `address`
  (`HOST:PORT`, the host the phone reached this server by), `iemToken`, and the session's `siteCa`
  (PEM) pinned (`Trust::Certificate`) with `machine` (the desk's own fingerprint: the receiver's
  `machine`, so no other machine of the site can answer in the desk's place). The receiver must
  be IDN's of v0.4.56-Beta91 or later: the desk refuses an older one with a message.
- **The phones' port** (HTTPS, `CANTOR_PHONE_PORT` 29215, IDN's desk network port; opened once
  the desk first runs, `503` while it doesn't): the desk's in-ear side for an `iem:` token
  alone, run by the desk itself as that token's holder: `GET /api/v1/iem` (the flow's
  description), `GET /api/v1/events` (the push channel: its mixes live both ways,
  `iem_meters`, `iem_playing`), `GET /api/v1/state` (its own mixes and the IEM channels; no
  `?after=` long poll), `meters`, `controls`, `schema`, and `POST /api/v1/iem_mix` on its own
  mixes (another mix `403`). Every
  other page `403`; no token `401`; another scope (`control`, `read`, a bus) `403`. Tokens are
  checked with the site's keys through the desk's own membership of this server's site (a
  member named "Cantor", `<data>/machine/cantor-member/`, joined while Cantor is on; never in a
  settings backup), which also gives the port the certificate the site signed; an archived
  phone's tokens are refused at once (the users' "not before"). The audio itself is the desk's
  in-ear flow: UDP 29224 (unicast) and multicast 29253 (`docs/PACKAGING.md` for firewalls); it
  too takes a phone's token only, from this machine as well.
- **Who talks, who listens:** a device's `talking` comes from the desk's
  `input_sources[n].talkers_ids` for the phones' desk input (each talker's lasting id: the
  phone's site name, never its shown name); `listening` from the desk's `iem.mixes[].who` (the
  mix the phone plays, as its receiver tells the desk).
- **Talk into the in-ears:** the `talk` command's `in_ears` (every mix) or `devices` (the mixes
  those phones play now; `409` naming any that play none) is the desk's own talkback into
  those mixes (`talkback {to_iem, iem_mixes}`): the receiver plays it over the musician's mix
  at `iem_db` (default 0 dB, −40 to +10) whatever they set, the rest of their mix down by
  `iem_dim_db` (default −10, −40 to 0) while it is heard; both may be given in `talk`. Nothing
  in the mixes changes.

<a id="cantor-idn-headphones"></a>**Headphones as IDN media** (capability `cantorIdnHeadphones`).
Opened with `?format=idn`, the headphones socket sends no sound but text `CantorHeadphonesMessage`s:
`{"type": "idnSource", "source": "BOX (Cantor)", "port": 5961, "channels": [50, 51], "solo":
false}` (the desk's own IDN source and the two of its channels the output patch gives the
headphone bus; `port` absent when unknown) at once and again whenever it changes (the patch moved
the bus, a solo came or went, the desk restarted), or `{"type": "unavailable", "message": "…"}`
while there is none (Cantor off, the desk starting, the patch carrying the bus nowhere). A PC with
an IDN Node receives those two channels alone (`InputConfig::audio_channels`, sound only) and
plays them; the Cantor desktop app does (through its Launcher's Node, else the machine's) and
falls back to the socket's chunks by itself when it can't. The desk announces its source for as
long as it runs; nothing is held per listener.

**The engineer's PC.** The headphones socket sends the desk's headphone bus (what is soloed, PFL,
or AFL with the desk's `solo_afl`; else the main mix) as Transept's monitor socket does, in
10 ms chunks (`CANTOR_AUDIO_CHUNK_MS`: 480 frames at 48 kHz) whatever the desk's block, one per
message: a 16-byte `TranseptMonitorHeader` (flag bit 0 while a channel is soloed, 2 channels,
48 kHz, `sequence` the first frame) and 16-bit little-endian stereo PCM. A socket that falls
behind (a big transfer sharing the site's link) keeps the newest 0.64 s and loses the oldest
(`sequence` jumps); `MonitorClient` plays at most 0.25 s behind and skips what arrives later.
The talkback socket takes chunks the same shape from the PC (1 or 2 channels at 48 kHz, stereo
folded to mono, at most 19 216 bytes; anything else closes it with `1003`), played on desk input
62; `TalkbackClient` sends 10 ms chunks, one per message. The microphone is heard only while talkback is on (`talk`). The talking PC sends `talk` on
the same socket: each text message is the command's body (`{"on": true, "wedges": true, …}` on
press, `{"on": false}` on release), run in order with the microphone (a quick tap's on and off
never pass each other) and answered with a text `CantorTalkReply` (`{}`, or `{"error": "…"}`
when refused). The socket gone (closed, dropped off the network), talk is turned off. `talk`
through `PATCH` still works (admins' tools, tests). `CantorStatus.talker` says a PC's
microphone is connected. `@vesper/client`'s `MonitorClient` and `TalkbackClient` are both ends in
the browser.

**A new desk** also gets, once: channel 30 (or the nearest free one below) "Talkback" as above;
the phones' meters at 10 a second (`desk {iem_meter_hz}`); and the headphone bus in the output patch (the last two
free desk outputs) when the patch doesn't carry it. The IEM flow for the musicians' phones runs
with the engine's defaults (UDP 29224, or another free port, multicast on, up to 32 phones). Its
FX buses: FX 1 "Vocal reverb", FX 2 "Delay", FX 3 "Chorus" (the engine's reverb, delay and
chorus) and FX 4 "Room reverb" (a short room); FX 5–8 off. A bus already renamed or given an
effect is left as it is. An FX bus's effect is its `effect` (`fx {fx, effect: {kind, …}}`), or
a plugin chain on it (`insert` with `{"fx": K}`, the effect then `none`).

**Saving.** The engine keeps the desk in its files as it changes, and saves it when it stops
(the server's stop, or Cantor turned off): a change made just before either is there at the next
start.

## TypeScript bindings

`bindings/` holds one `.ts` file per type and an `index.ts` that re-exports all of them, along with `PROTOCOL_VERSION` and `PREVIEW_HEADER_LEN`. The files cover every protocol type and every model type the UI receives. In the bindings:

- ID newtypes are `string` aliases.
- `Link<T>` stays generic.
- Fields that serde omits are optional (`?`).
- `serde_json::Value` becomes `unknown`.
- 64-bit integers are `number`.

```ts
import type { ServerMessage, Command, ShowState, Presentation } from "./bindings";
```

The `bindings` test fails when the committed files are stale. After changing a wire type, regenerate them:

```sh
UPDATE_BINDINGS=1 cargo test -p protocol --test bindings
```

The `wire` test serializes sample values with serde and checks that every field name and tag exists in the TypeScript, and that every required TypeScript field is actually sent. On the model side, a field that serde may omit needs a `#[cfg_attr(feature = "ts", ts(optional))]` annotation (or `ts(as = "Option<_>", optional)` when it is not an `Option` and only the struct-level `#[serde(default)]` applies). The test catches a missing one.

## Trying it

```sh
vesper --data <dir>                                              # 0.0.0.0:5555, mDNS on
cargo run -p vesper-server --example ws_probe -- --addr 127.0.0.1:5555  # hello, state, triggers, preview, thumbnails
cargo run -p vesper-server --example ws_probe -- --discover             # mDNS browse
cargo run -p vesper-server --example ws_probe -- --codex                # Codex status, collections, then codexChanged / documentChanged as they come
cargo run -p vesper-server --example ws_probe -- --codex-search grace --codex-collection all --watch-seconds 0
```

Environment: `VESPER_VIDEO_DECODE=software` (same as `--software-decode`) and `VESPER_VAAPI_DEVICE=<render node>` (default `/dev/dri/renderD128`).
