# Remote access and the link transport

The site's machines and apps reaching the site's server from off site, over IDN's link: the
Site Manager's link component (IDN Open Protocol, `idn-site-manager`, "Reaching it from off
site"). The wire format is in `crates/protocol/README.md`, "Remote access".

## What IDN's link gives

- A link starts on a WebSocket (TCP, `/idn/link` on the link's HTTP port, 8080) and moves to
  QUIC (UDP 29206) by hole punching (STUN) or through a forwarded port: the router asked (PCP,
  NAT-PMP, UPnP IGD) or forwarded by hand.
- Machines are given the site's public addresses (at most 16; `idn://host:29206`,
  `wss://host/idn/link`) at every link connection and keep them.
- A built-in DDNS updater (dyndns2, Cloudflare, DuckDNS) keeps names on the public address a
  STUN server sees.
- A Cloudflare Tunnel it runs (`cloudflared`: a quick throwaway name, or a dashboard tunnel's
  token and name) for sites behind carrier-grade NAT.
- Live streams to the site's services (`Service {name, target, tags}`; a target can be a handler
  the hosting program registers with `SiteManager::serve_streams`), and large files.

## Decisions (owner)

1. Machines **and** apps go off site; once a TCP (WebSocket) link is up it upgrades to QUIC; all
   app and machine communication and data go through the link.
2. LAN traffic goes through the link too: one path everywhere (on site it links to the server's
   LAN address).
3. PCs join the site as machines: the Launcher does it at pairing and holds one link per PC;
   Oriel, Transept and Cantor go through it via a local proxy, so the frontends keep HTTP/WS.
4. Vesper's machine traffic (Codex sync, Mosaic files, server to server) moves onto the link in the
   same step.
5. `cloudflared` is not bundled: the Launcher installs it as a dependency when the Cloudflare
   tunnel is turned on and keeps it updated (official Cloudflare builds, verified).
6. The settings live in the site server's settings (Vesper Site Manager ▸ Remote access, site server
   only).

## R4: remote access on the Site Manager's host API (done)

Since IDN Beta50 the Site Manager **owns** remote access (idn-site-manager §SM.17.2): its saved
setting wins over start settings (the start settings' DDNS and tunnel are taken in once, then
ignored), so Vesper's own copy (R1 below) silently stopped applying. IDN gives a host an API for
exactly this page, and Vesper's page is now UI over it:

- `crates/vesper-site/src/remote.rs` is a thin adapter over `host::Handle::remote_access()`
  (the setting, tokens never: `token_set`), `set_remote_access()` (the whole setting, checked
  first, each part at once, a token left out keeping the one there is) and `reach()` (how the
  site is reached now). `GET/PUT /api/v1/site/remote-access` keep their path, roles, `If-Match`
  and audit; `503` without the site's Site Manager or its link.
- **The Site Manager's** (IDN's saved setting, the one store): the forwarded addresses
  (`quicPublic`, an ordered list of `host:port` or `*:port`, at most 8), hole punching (`stun`, the list; empty: off; IDN's default servers offered as
  `stunDefault`), asking the router (`portmap`), DDNS (dyndns2 / Cloudflare / DuckDNS), the
  tunnel (quick / token) and site media (`siteMedia`, a switch; its other fields sent back as
  read). Applied at once: no Site Manager restart.
- **Vesper's own** (no IDN equivalent; IDN takes them only as start settings): the public
  addresses machines are given (`publicUrls`, before the LAN's; one place kept for a tunnel's)
  and the router to ask by PCP / NAT-PMP (`portmapGateway`), in `machine/link-start.json`; a
  change restarts the Site Manager. The link's listen addresses, the LAN addresses and which
  PCs may open `vesper.api` (`LINK_PC_TAG`) stay Vesper's as before.
- **Removed:** the on/off switch (`enabled`: an "off" in Vesper could no longer turn IDN's saved
  DDNS or tunnel off; each part has its own switch now), Vesper's settings and secrets files
  (`machine/remote-access.json`, `machine/remote-access-secrets.json`: deleted at start, one log
  line; beta, no migration), the code that turned them into start settings, Vesper's own checks
  of the Site Manager's parts (IDN checks them; Oriel still says what is missing before Apply),
  "clear a token" (IDN's setting has none) and `SiteConfig::reach_internet` (Vesper hands IDN
  nothing that reaches the internet; tests use `.invalid` names and no STUN, port mapping or
  tunnel).
- **Status** (`reach()`): each service's reach from off site (`services`: the machines' link,
  Voice, site media; `yes` on the door's UDP port, `viaWebsocket` only over HTTPS, `no`), site
  media's state, the public address and the punched `ip:port` STUN saw, the router's mapping
  and until when, the DDNS and tunnel state, the machines linked.
- **cloudflared:** owner decision 5 stands. IDN looks for it by `IDN_CLOUDFLARED`, else the
  `PATH` (Windows: also "its installer's folder"). The Launcher reads the tunnel from
  `machine/remote-access-tunnel.json` (the server notes the Site Manager's tunnel there at each
  start and change) and installs as before (`/usr/bin` by the .deb; `%ProgramFiles%\cloudflared\`
  on Windows). Which Windows folder IDN means, and whether a tunnel set through the API takes
  `IDN_CLOUDFLARED`, is asked of IDN; until answered the Windows install stays where it was.
- **Firewall:** UDP 29206 (the door) and the link's HTTP port only (`docs/PACKAGING.md`).
- Vesper Site Manager ▸ Remote access keeps its look; the master switch is gone; a "From outside" block
  says each service's reach in plain words ("On the fast path", "Only over HTTPS, slower",
  "Not from off site"); a Site media card; Apply says whether it restarts the link.

## Wave 1

### R1 Server (done; its settings store and secrets file replaced by R4 above)

- `crates/vesper-site/src/remote.rs`: the setting "remote access" (off by default) starts the
  Site Manager with its link component; `GET/PUT /api/v1/site/remote-access` (admins, `If-Match`):
  public addresses (at most 16, the tunnel's counting as one), router port mapping and its
  gateway, a forwarded `host:port`, STUN on/off and its servers (IDN's default when empty), DDNS
  (`off|dyndns2|cloudflare|duckdns`, names, user, server, IPv6, check interval) and the tunnel
  (`off|quick|token` and its name).
- Secrets (the DDNS token, the tunnel token) are write-only: kept in
  `machine/remote-access-secrets.json` (owner only: `0600`, a protected ACL on Windows); neither
  that file nor `machine/remote-access.json` is in a backup; answers say `tokenSet`.
- Status: the link running (its error), its HTTP port, the addresses machines are given, the
  public IP STUN saw, carrier-grade NAT suspected (the router's outside address isn't public, or
  isn't the one the internet sees) and why, the router's mapping, the DDNS and tunnel state,
  `cloudflared` installed or not, and the machines linked now (`lan`, `internet` or `tunnel`).
- Applying restarts the site's Site Manager: IDN's host has no way to restart only the link
  component. Machines and apps reconnect within seconds.
- The Vesper API is offered over the link as the service `vesper.api`: a stream carries
  HTTP/1.1 (WebSocket upgrades too) answered in-process by the server's router, no TCP hop. A
  request over the link is never the server machine's own (`--trust-localhost` doesn't apply);
  the machine it came from is a request extension (`LinkPeer`) for wave 2.
- Launcher (`crates/vesper-launcher/src/cloudflared.rs`): while the server's tunnel is on, it
  installs the latest `cloudflared` from Cloudflare's GitHub releases
  (`cloudflared-linux-amd64.deb` with `dpkg -i`, `cloudflared-windows-amd64.exe` into
  `%ProgramFiles%\cloudflared\`), only when its SHA-256 matches the one Cloudflare publishes in
  the release notes, and looks for a newer one every 6 hours. The server finds it by
  `IDN_CLOUDFLARED` or the `PATH` (and that folder on Windows) and reports
  "cloudflared not installed" otherwise.

### R2 Oriel (done)

Vesper Site Manager ▸ Remote access (`apps/site-manager/src/lib/pages/site/RemoteAccessTab.svelte`, its logic in
`remoteAccess.ts`), shown on the site's server only (its Site Manager runs there):

- Every paired PC reads it (`GET` needs only a paired PC; never a token); admins change it, others
  see it read-only with "Unlock admin…" / "Sign in…" as the access setup needs.
- On / off; the public addresses (at most 16, the tunnel's counting as one): typed ones, those
  whose name DDNS keeps marked "DDNS", the tunnel's filled in and marked "From the tunnel", and
  "Add idn://name:29206" for each DDNS name not given yet.
- Router: "Ask the router to open the port" (an optional router address) with what it mapped or
  why not; "I forwarded it myself" with the forwarded `host:port`.
- Hole punching on / off and the STUN servers (none: IDN's default).
- DDNS: provider, names, dyndns2's server and user, the token (write-only: "set", Clear, a new one
  typed), IPv6, the check interval in minutes, its last update and address.
- Cloudflare tunnel: Off / Quick test name (its name changes at every start) / Token + public
  name; connected, its address and restarts; "cloudflared not installed" until the server's
  Launcher has installed it.
- Status: running or why not, the link's HTTP port (8080) and QUIC port, the public IP, the CGNAT
  warning in plain words ("Your internet provider shares one address between customers: only
  the Cloudflare tunnel works here") with its reason, the port, the machines linked (from
  outside counted). Read again every 5 s while open.
- The form checks what the server would refuse before Apply; Apply says it restarts remote
  access (machines and apps reconnect within seconds); a stale revision reads the settings again.

Not yet: the Launcher's own cloudflared state (installing, updating, its version) isn't reported
to the server, so the page knows only installed or not.

## Wave 2

### L1 Link core (done: server, pairing, Launcher, `vesper-link-client`)

- **The link runs whenever the site runs** (`crates/vesper-site/src/remote.rs`), remote
  access on or off: the server always hands IDN its link component (WebSocket on 8080, QUIC on
  29206). Off, machines are given only the server's LAN addresses (`SiteConfig::lan_hosts`:
  up to 2 IPv4 addresses of interfaces that are up, not loopback, link-local or VPN;
  `idn://<ip>:29206`, `ws://<ip>:8080/idn/link`), nothing goes to the internet; on, remote
  access adds the public addresses (first; the LAN's after them while there is room in IDN's 16),
  STUN, port mapping, the forwarded port, DDNS and the tunnel.
- **Who a request over the link is:** `LinkPeer {machine, name, pc}` (`pc`: the PC row the
  machine was enrolled for, from its `vesper-pc` tag, while both exist), and a stand-in peer
  address per machine (`site::remote::link_peer_address`: a unique-local IPv6 address whose
  /64 is made from the fingerprint), so every per-address limit counts per machine, and it is
  never the server machine's own.
- **Pairing enrols the PC:** a Launcher's pairing answer carries `linkToken` (minted by the
  Site Manager's link: single use, one hour, labelled with the PC's name and tagged
  `vesper-pc=<pc id>`); only machines with that tag may open `vesper.api`. Removing the PC
  revokes its link machine. Oriel's own pairing (no Launcher) gets none. The token's name is
  only the label the machine enrolls as (IDN Beta63: every list names a machine by its Node's
  own name): once the PC joined, the server sets its Node's name to the PC's row name
  (`SiteCommand::Node {name}`), and again at every rename of the row
  (`crates/vesper-site/src/machine_names.rs`). Since IDN Beta64 the Site Manager sends a
  Node's settings on the trust connection, else on the link, so a Launcher's own Node on the
  link alone is named too.
- **`crates/vesper-link-client`:** `node::LinkNode` (an IDN Node hosted in the process with the
  link and no local API, `auto_site = false`, joined by the token; IDN reconnects and keeps
  the site's newest addresses), `lan_first` (the token's addresses with the server's LAN
  address first), `proxy::Proxy` (`127.0.0.1:<port>`: each TCP connection one `vesper.api`
  stream, bytes both ways, so HTTP and WebSocket pass as they are; while the link is down a new
  connection waits up to 15 s, then `503` with why). Each stream is opened in one of IDN's
  classes from the connection's first request (`class::class_of`, a table of the server's
  routes): **realtime** for the live sockets (`/ws`, Cantor's meters, headphones and talkback,
  Transept's video and sound monitor), **bulk** for file transfers (Codex media chunks and
  blobs, media files, packages, exports, update packages, logs; any body over 1 MiB),
  **normal** otherwise. Per request, on one stream: opening a link stream waits for the Site
  Manager's answer (a round trip on a slow link), so a keep-alive connection keeps its one
  stream, opened in its first request's class, and the proxy moves it to each later request's
  class as that request starts (`class::Requests` finds the starts from the heads and
  `Content-Length`s; IDN's `LinkStream::set_class`); the server moves its side to each
  request's class before answering (`vesper_server::link_api`). A WebSocket or a chunked
  request body ends the tracking (the connection keeps its class). Through the machine's
  Node's local API the same (IDN Beta64: `GET /streams/{service}?class=…`, and a text message
  `{"class"}` for each change; `vesper_link_client::local`).
- **Launcher** (`crates/vesper-launcher/src/link.rs`): takes the pairing's token, starts the
  link Node (`<state>/link-node/`) and joins (the server's address it paired with first), runs
  the proxy and tells the apps where it is: `GET /launcher/v1/link` → `LauncherLink`. Started
  again with the Launcher while the machine is in its site; left and removed when it leaves.
- Tests: `vesper-server` `site::link_pcs` (a Launcher-like client joins with the token, HTTP and a
  WebSocket through the proxy, the link dropped by a Site Manager restart and back, the PC
  removed and its machine revoked); `site::remote_access` (the link runs with remote access off);
  the proxy's and the token's unit tests.

### L3 Machines on the link (part done: one Node per machine, pruned PCs)

- **One IDN Node per machine.** A Node a Vesper program hosts (`crates/vesper-idn-host`: the
  Vesper server, Vesper Mosaic Display) now runs IDN's link (`MachineNode::link`, in-process)
  and the Node's local API on `127.0.0.1:29208` (`vesper_idn_host::LINK_API`; its bearer
  token in `<data>/idn-node/api.token`, readable by administrators and the service only).
  On a machine with a Vesper server or Mosaic Display installed, the Launcher starts no Node
  of its own (that would be a second site clock and a second listener): it joins with the
  pairing's token through that Node's local API (`POST /join`) and its proxy opens
  `vesper.api` there (`GET /streams/vesper.api`, a WebSocket made a byte stream:
  `vesper_link_client::local`, `LinkNode::machine`). Why this way round: the server and the
  display box already are the machine's Node (their site membership, outputs and sources
  live on it) and start at boot without the Launcher; the Launcher restarts for its own
  updates. A PC with only apps keeps the Launcher's own hosted Node. Leaving the site (the PC
  unpaired) never takes the machine's Node out of its site: that is its program's. A server
  or display installed after the PC paired moves the link to the machine's Node at the
  Launcher's next look; that Node joins with the next pairing's token (beta: no migration).
- **The site's own server PC has no link.** Its Node is told the Site Manager beside it is its
  own (`set_own_site_manager`), so it is in the site without joining and refuses an enrolment
  token. The Launcher asks the server on loopback whether it runs this PC's site, and then its
  proxy goes straight there: each connection a loopback one upgraded at
  `GET /api/v1/pc-door` (`Upgrade: vesper-pc`; `vesper_link_client::here`,
  `link_api::with_pc_door`), served as over the link (a paired PC's, with its key; never the
  server machine's own). It needs no network and no address.
- **A PC row that goes because its keys were revoked elsewhere** (Vesper Site Manager ▸ Devices, the
  unused-key sweep, a pairing whose answer reached no one) revokes its link machine, as
  Remove does (`Site::prune_pcs`).
- Tests: `site::link_pcs::a_launcher_beside_a_vesper_program_links_through_the_machines_one_node`
  (a Node as `vesper_idn_host` hosts it, the Launcher-like client through its local API:
  HTTP and a WebSocket over it, one machine linked, the client's stop leaves the Node
  linked) and `site::link_pcs::a_pc_row_pruned_for_its_revoked_keys_revokes_its_link_machine`;
  `vesper-link-client`'s and `vesper-idn-host`'s unit tests.

Not yet (later lanes):

- Machines' Vesper traffic onto the link: Codex sync and Send to / Open from (today IDN's
  `channel/1` on the site's LAN trust, `crates/vesper-codex/src/link.rs`), the server's calls
  to Mosaic Display boxes (HTTPS to the box's site certificate,
  `crates/vesper-server/src/mosaic/client.rs`) and the slideshow/logo files it puts there.
  The plan (IDN's link is a star, idn-link.md §L.9.3: a machine's link goes only to its
  Site Manager, never machine to machine):
  - **To the site's own server** (a box's Codex sync with the site server's Codex, its
    backups, presence): a site service the server serves in-process, one hop, like
    `vesper.api` (a `vesper.codex` service, `SiteManager::serve_streams`).
  - **From the site's server to a box** (Mosaic's calls and files to a display box, the
    Codex's pushes): the box offers its API as a service of its machine's Node
    (`Handle::link().serve_streams`), and the server opens it with the Site Manager's
    `open_stream(fingerprint, service)`: one hop too.
  - **Between two machines that aren't the site's server** (a box showing another box's
    own Codex, server to server off the Site Manager): a relayed site service,
    `Service { name, target: Target::Machine { machine, service }, tags }` (the
    `IDN_LINK_SERVICES` form `name=machine:NAME/service`), offered by the target machine's
    Node as above; the Site Manager copies the bytes both ways and the target sees who
    opened it (`Incoming::from_machine`, `{"from": {"fp", "name"}}`). This is an **extra
    relay hop** through the site's server (box → site server → box), where `channel/1`
    went straight across the LAN: more latency and the site server's bandwidth for those
    bytes (media copies between boxes above all).
  Traffic to the site's own server stays on one hop (`vesper.api`, or a `vesper.codex`
  service served in-process); only box-to-box goes through a relayed service. IDN plans a
  "one site entry point" with direct machine-to-machine links (around Beta50): nothing here
  is built on it (no `sitelink.*` settings, no port 29205) until it is released.

#### L3b (wave 4): boxes on the link, their traffic moved (part done: join and services)

Owner: all machine traffic goes on the link, so every machine that joins the site (a Vesper
server joining another server's site, a Mosaic Display box) is enrolled on the link by token
at join, like a Launcher's PC at pairing.

- **Join flow.** A box's machine Node joins on the LAN as today (code or approval:
  `crates/vesper-site/src/joins.rs`, `devices.rs`; the box side
  `crates/vesper-server/src/mosaic/node.rs` `Nodes::join_own_site` / the site join, and
  `crates/vesper-mosaic-display/src/node.rs`). Once it is a member, the box asks the site's
  server for a link token over the LAN with its machine's site token (as Mosaic's box API
  checks it: audience pinned to the fingerprint), e.g. `POST /api/v1/site/machine-link`;
  the server mints it with `Site::mint_*` beside `mint_pc_link_token`
  (`crates/vesper-site/src/remote.rs`), named after the device, tagged
  `vesper-machine=<fingerprint>` (a new tag beside `LINK_PC_TAG`, protocol constant), and
  answers it with the server's LAN link addresses first (`lan_first`). The box enrols its
  own Node (`MachineNode::link()` → `LinkHandle::enrol`; `vesper_idn_host` already runs the
  link). It asks again whenever its link status says not enrolled (a revoked or new site).
  Removing a device (`devices.rs` remove, `Site::remove`) revokes its link machine, as a PC
  row's does (`revoke_pc_link`).
- **Services** (`remote.rs`'s link component config): `vesper.codex` (`Target::Handler`,
  tag `vesper-machine`) served by the site server in-process into the Codex's
  `link::CodexHandler` (`crates/vesper-codex/src/link.rs`); each box offers
  `vesper.codex` (a box showing its own Codex) and `vesper.mosaic` (a display box's API,
  `crates/vesper-mosaic-display/src/api.rs`' router) with `LinkHandle::serve_streams`; a
  box-to-box Codex is a relayed site service per box (`Target::Machine`), added when a box
  starts showing its own Codex (`site_codexes.rs`).
- **Clients moved:** the Codex's `channel/1` requests (`mirror.rs` `ask`/`ask_api`,
  `write_through.rs`, `sync_run.rs`, `adopt.rs`, `backups/remote.rs`) become requests on a
  `vesper.codex` stream (one request per stream or a framed request/answer protocol; the
  bulk `docs` pages stay under IDN's limits; media pieces streamed, never a stored item over
  16 MiB); the Codex's pushes go the other way (`SiteManager::open_stream(fp,
  "vesper.codex")`). Mosaic's client (`crates/vesper-server/src/mosaic/client.rs`
  `Http::call`, and the slideshow/logo uploads in `mosaic/slideshow.rs`) speaks HTTP/1.1 on
  `open_stream(fp, "vesper.mosaic")`, the box's identity being the link's (no TLS pinning
  needed on the link). The LAN paths are removed once both ends speak the link (beta: no
  fallback kept, no backwards compatibility).
- **Tests (run):** a box joins and is enrolled on the link (one Node, tagged); a box removed
  is revoked; two servers of one site sync a Codex collection over the link (the existing
  `codex::` mirror tests moved onto it), a write-through and a push; a box showing another
  box's Codex through the relayed service (the target sees `from`); a Mosaic box read and a
  file put over the link (`site::mosaic`); the link dropped (a Site Manager restart) →
  requests retried and the sync resumes from its saved position.

##### L3b as built (steps 1 and 2 of 4)

Order of the work (scope guard): (1) join flow, enrolment and revocation, (2) the services
registered, (3) the Codex's clients moved, (4) Mosaic's client moved. Steps 1 and 2 are done
here, step 4 in L3c (below); step 3 is not (below), so the Codex's LAN path stays.

- **Join flow (done), changed from the plan:** a box can check the site's tokens but can't get
  one for the server's audience, so the box doesn't ask: the site's server hands the token over
  channels already authenticated both ways. `Site::machine_link_token(fp, name)`
  (`crates/vesper-site/src/remote.rs`): only for a live device of the site that isn't on the
  link yet (`Site::machine_on_link`: a link machine, not revoked or left, tagged
  `vesper-machine=<fp>` or with that fingerprint; one with the fingerprint but no tag is tagged
  then), one hour, at most one per two minutes per machine, the server's LAN link addresses
  first. A **display box** gets it from Mosaic's poll (`POST /api/v1/link` `{token}` on the
  box's API, with the box's site token, over the HTTPS that checks the box's certificate); the
  box's hosted Node enrols (`MachineNode::link().enrol`). A **Vesper server that is a machine
  of the site** (a show box) gets it in the answer to its presence report (`linkToken`, for
  the Node the report names as `node`); its hosted Node enrols on a thread of its own. Both
  retry by themselves: while the machine isn't on the link, a new token goes out every two
  minutes. **Removing a device** (`Site::remove`) revokes its link machines
  (`Site::revoke_machine_link`: tagged with it, or its fingerprint).
- **Services (done):** the site's server serves `vesper.codex` in-process (`Target::Handler`,
  machines tagged `vesper-machine`; `Site::set_link_service`, registered at every start of the
  link like `vesper.api`), answered by its Codex's `CodexHandler` (a link peer counts as a
  machine of the site: the link checked it). The framing (`crates/vesper-codex/src/link_stream.rs`):
  one request per stream, `{v, kind}` + payload, answer `{v, reply, error?}` + payload, frames
  of at most 16 MiB; the request kinds are `channel/1`'s. A show box offers `vesper.codex` on its
  own Node (`crates/vesper-server/src/codex/link_service.rs`, every minute): a stream the site's
  server opens is the site's Codex's (its pushes), one relayed from another machine is that
  machine's; the mirror's handler answers both. A display box offers `vesper.mosaic` on its
  Node: its network API as HTTP/1.1 on the stream, site tokens still checked. No relayed
  `Target::Machine` service is configured yet (one per box showing its own Codex needs a Site
  Manager restart to add, since site services are start settings; the later step can instead
  have the site server's handler open the target box's `vesper.codex` itself and copy).
- **The Codex's clients (step 3): done later** ("L3b step 3", below, once LIB1 brought the media over the link). Before that: its media went through IDN's media library
  (`idn_library::Library::find_on_via` / `Cache`), which speaks only `channel/1`: moving the
  Codex's requests alone would leave the media on the LAN path anyway, so `mirror.rs`,
  `write_through.rs`, `sync_run.rs`, `adopt.rs` and `backups/remote.rs` stay on `channel/1`
  (asked of IDN: a library carrier over the link, or the recommended way). What is left: a
  `vesper.codex` client (open, `link_stream::ask`) in place of `channel.request` in those five,
  the pushes by `SiteManager::open_stream(fp, "vesper.codex")`, a relay for box-to-box, and the
  media over the link; then remove `channel/1` and the LAN trust paths.
- **Mosaic's client (step 4): done in L3c**, below.
- **Tests (written, not run in the lane):** `site::mosaic::a_display_box_is_enrolled_on_the_sites_link_and_revoked_when_removed`
  (a token through `POST link`, one per retry time; a Node joined with it is on the link
  tagged; it opens `vesper.codex` and its `hello` is answered; the device removed, its link
  machine revoked); unit tests `vesper_codex::link_stream` (a request and its answer, frames
  over the limit, another version), `codex::link_service::who_a_stream_is_from`,
  `vesper-site` `a_machines_token_has_the_lan_first`, `vesper-mosaic-display`
  `a_link_token_reaches_the_nodes_join_over_https_only`.

##### L3c Mosaic's calls over the link (done)

Owner decision: all machine traffic on the link. The site's server reaches a display box only
through the site's link, except for the one call that gets it there.

- **Every call to a box** (reads, feeds, settings, identify, test pattern, power, thumbnails,
  diagnostics, sound cards, slideshows, the logo, the probe that confirms a Launcher's claim)
  goes to the box's link service `vesper.mosaic` through the site's Site Manager:
  `Site::ask_machine(fp, MachineAsk)` (`crates/vesper-site/src/remote.rs`) finds the device's
  link machine (tagged `vesper-machine=<fp>`, a connected one first, else the one with that
  fingerprint), opens a stream (`SiteManager::open_stream`), writes one HTTP/1.1 request
  (`Connection: close`) and reads the answer; `mosaic/client.rs` (`SiteLink`, `BoxLink`) builds
  the request with the box's site token as before. Stream classes: **normal** for control
  calls (10 s for the whole exchange), **bulk** for files (`PUT media/…`, slideshow stills;
  120 s). No TLS on the stream: the link authenticates the machine; the box still checks the
  token.
- **The exception, `POST link`** (the box's enrolment token): straight to the box's address
  over HTTPS with its own LAN certificate (`lan_client_config`), as before, because a box can't
  be reached over the link before it has joined it. It is sent only when a read over the link
  says the box isn't on the link. A token the box didn't answer for (the address didn't
  answer) is kept and sent again each round, the next address tried, for 30 minutes; one it
  answered for (taken or refused) isn't, and the next comes after `MACHINE_LINK_RETRY`. The
  box takes it at once (`202`, `joining`) and joins in the background, one join at a time
  (bug run 2: its join may wait 30 s, the server's call 4 s, so a slow join was taken for no
  answer and the token sent again); until the next token, each round asks the box's
  `GET link` (same address, same certificate check) and shows "it is joining the site's link"
  or "it didn't join: <why>". A box
  that answers `404` (an older build) reads "update this box: it can't join the site's link".
  The box addresses (admin, its Node's, its Launcher's) serve this call only now.
- **What a user sees while a box isn't on the link** (just joined, its enrolment still running,
  an older build): the box isn't reachable, its screens offline, the problem "the box isn't on
  the site's link yet" (with why, when its token didn't reach it or it refused it); changes for
  it are kept and sent when it is read again, as for a box away. Joined but not connected: "the
  box isn't connected to the site's link yet"; on the link but not offering its API there yet
  (a box offers it within a minute of its link starting): "the box doesn't offer its API on the
  site's link yet". Every 5 s round reads again.
- **Removed:** the HTTPS path for every call but `POST link` (no fallback); the claim probe's
  per-address HTTPS loop.
- **Tests:** `site::mosaic::a_display_boxs_calls_and_files_go_over_the_sites_link` (a fake box
  with its own Node on the link and two ports: only `POST link` comes to its address; its reads,
  a feed and the logo upload come over the link), `site::mosaic::a_box_not_on_the_link_says_so_and_still_gets_its_token`,
  the Mosaic tests' fakes now join the link with the token they are handed and offer their API
  there (`BoxNode`, `serve_fake`); unit tests `mosaic::client::calls_go_over_the_link_in_their_class`,
  `a_box_off_the_link_gives_a_plain_reason`, `a_box_is_reached_only_with_its_own_certificate`
  (now `POST link`).

##### L3b step 3 The Codex's requests over the link (done)

A show box whose site's Codex doesn't answer on the LAN asks it over the link.

- **Which way** (`crates/vesper-codex/src/mirror.rs`, `Way`): the hello on the box's channel
  first; no answer there and the box's Node on the link, a `vesper.codex` stream through the
  Node (`codex::Server::open_codex_stream`), one request per stream (`link_stream`'s framing).
  From then on every request to the site's Codex takes the link: documents (index, docs,
  changes), writes and searches (write-through), settings backups and restores, presence, the
  dormant collection's upload, synced collections. Bulk for documents and packages, normal for
  the rest. Each poll tries the LAN first again (3 s) and goes back once it answers; a request
  already sent finishes on its way; a refresh right after a write stays on the way it has.
  Another box's own Codex is reached on the LAN only. Status: `sync.docsVia` (`lan`/`link`),
  beside `mediaVia`; Vesper Site Manager ▸ Codex says both in words.
- **Who the box is** on the site's server: a stream comes from a link machine; the site's
  server maps it to the device by the tags it gave it (`vesper-box=<box>`, else
  `vesper-machine=<device>`, `link_stream::device_of`), so presence, backups, write-through
  and "which Codex this box shows" see the same box as on the channel.
- **Pushes:** the Codex notes which boxes asked over the link and sends them `changed`,
  "restore queued" and "follow changed" over the link (`SiteManager::open_stream` to the box's
  Node, its `vesper.codex`), the others on the channel. The box's poll (`mirror_poll`, 30 s)
  is the fallback, so a change reaches an off-site box within about a second when the push
  arrives, else within 30 s.
- **First join** still needs the LAN: the box's Node is handed its link token in the answer
  to its presence report over the channel.

##### LIB1 The Codex's media library over the link (IDN Beta63; done)

IDN Beta63 serves the site's media library over the machine link: the Site Manager's program
serves it (`SiteManager::serve_library`), a hosted Node's program reaches it
(`LinkHandle::library`), the same `idn_library::Library` and `Cache` as on the LAN. One
library per site over the link (IDN's design); a library kept on another machine is relayed
there (`serve_library_on(Some(machine))`, that machine's `LinkHandle::serve_library`).

- **Host side** (`crates/vesper-codex/src/link_library.rs`): the site's server hands its Site
  Manager a hook (`Site::set_link_hook`, run at every start of the link, since IDN forgets
  both at a restart): its own Codex library served in-process, or the streams relayed to the
  chosen box's Node (found on the link by its `vesper-box`/`vesper-machine` tags). The link
  service `site.library` (`protocol::LINK_LIBRARY_SERVICE`) is for machines tagged
  `vesper-machine` only. A box showing its own Codex serves its library on its own Node's link
  every minute.
- **Setting** (Vesper Site Manager ▸ Codex ▸ Media off site, admin, `GET`/`PUT /api/v1/codex/link-library`,
  `codex/link-library.json`): "The site's media library is on: this server | <box>", by the
  Codex's server ID (so one or several libraries both fit later). Default: this server when
  its library is open, else the one box showing its own Codex when there is exactly one.
- **Show boxes** (`mirror.rs`): the library on the LAN first; not found and the site's link
  carrying the shown Codex's library (the site's hello says whose, `linkLibrary`; kept in
  `codex-cache/link-library.json`), over the link with the same cache; status `sync.mediaVia`
  (`lan`/`link`) and `sync.mediaNote`. Back on the LAN at a poll once found there, never while
  a file is copied. A box showing another Codex than the link's stays on the LAN and says so.
- Documents over the link: L3b step 3 above. Vesper uploads media over HTTP to the Codex box, not through the library, so IDN's
  "a cut upload over the link starts again from byte 0" (Beta63) doesn't touch Vesper.

### L2 The apps through the link (done)

- **`ServerLink` (`@vesper/client`)**: the site's server this PC's Launcher is linked to (the
  key handoff's `baseUrl`, or a server answering with its `serverId` at another address) is
  reached only through the Launcher's proxy (`LauncherLink.proxy`), the LAN included:
  `baseUrl` is the proxy, `address` the server's own address (shown in the status pill, the
  settings page, remembered as the last server; Oriel's "is the server on this PC" check uses
  it). Apps ask the Launcher with the shell command `launcher_link` (Oriel, Transept and
  Cantor's `src-tauri/src/launcher.rs`).
- **Auth**: each request carries the app's own key as before; the server sees it as the PC's
  machine (`LinkPeer`) and finds the key's PC row and role as over TCP (tested: an operator
  PC's setup refused over the link and directly alike).
- **Sockets**: events, previews, meters, monitor/headphones and talkback pass the proxy as
  bytes (text and binary frames; tested with Cantor's meters). A dropped link ends them; the
  app's socket reconnects through the proxy once the link is back (the proxy's port is
  `LINK_PROXY_PORT`, 5559, when free, so it is the same after a Launcher restart).
- **No link yet** (the Launcher starting, linking, the link down, no Launcher answering): the
  connect screen shows one state, "Waiting for the Launcher's connection to <site>", and
  connects by itself once it is up (every 2 s); connected, the reconnect banner says the same.
- **Pair again**: a PC in a site with app keys but no link and no token (paired before the
  link, or its token expired: it lives an hour) gets `LauncherLink.pairAgain`; the apps and
  the Launcher's window (This PC ▸ Site) say "Pair this PC again to connect" (leave the site,
  join again). No migration.
- **The token survives a Launcher restart**: kept in the keys' file (`site.json`,
  `SiteKeys.linkToken`, owner only) until the PC has joined with it; a new pairing's token
  replaces a running link.
- **Vesper Site Manager ▸ Remote access**: the status says the site's link runs (LAN and, with remote
  access on, from outside), its port, and the machines and PCs linked, with remote access on or
  off; Apply says every PC, app and machine reconnects.
- Kept direct: servers that aren't the Launcher's site server (another site's, a show box of
  the site: the link reaches the site's server only), the browser build, dev builds and tests
  against the stub server, and the Launcher's own pairing step.
