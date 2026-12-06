# Vesper Transept plan

Vesper Transept is the livestream switcher of the Vesper family. Owner decisions:

- The switcher engine runs **inside the Vesper server**, turned on by the box's Transept
  setting (`PUT /api/v1/transept`). It isn't a separate service.
- The engine is IDN's `idn-switcher` (the `idn_switcher` library), used through its public API
  only. Library problems go to the IDN maintainers as black-box reports and are never patched or
  worked around here.
- The UI is its own product, `apps/transept`, which the owner is designing. The server lanes
  expose what it needs.

## Done: cameras (lane 1)

- PTZ cameras kept on the box (`machine/transept.json`): name, model (`generic`, `ptzOptics`),
  network source, control (network, or VISCA over IP / TCP / UDP with address, port and reply
  timeout), and names for presets 1–16.
- Moves (the pan pad with speed, Wide/Tele, auto focus, manual focus near/far/stop with speed,
  stop, home), preset recall, store and rename over REST; camera status in `transeptChanged`.
  Operators move cameras and admins set them up. See the protocol README, "Transept".
- Camera status from the engine's VISCA replies (IDN v0.4.7-Beta46): `online`/`unreachable`
  from whether the camera answers (over UDP too, within its `replyTimeoutMs`), the last reply
  (`ack`, `done`, `error` with VISCA's code), and a recalled preset's `movingTo` cleared when the
  camera says `done` (5 s remain as a backstop for network cameras).
- The engine starts and stops with the setting and restarts on request, at 1280 × 720 at 30 fps
  on the CPU. Its program output isn't announced on the network
  (`SwitcherConfig::publish_program = false`, `programPublished: false`), so turning Transept on
  doesn't add a black `HOST (Transept)` source. Lane 2 publishes it
  (`Switcher::publish_program(true)`).
- **Not in the engine:** PTZOptics' HTTP-CGI control isn't in IDN and isn't planned. Image
  settings (exposure, white balance) aren't part of the engine's camera control.

## Later lanes

Each entry lists what the engine already offers, per its README at v0.4.7-Beta46.

### 2. Switcher core: program, preview, transitions

- **Engine:** scenes are the only things on the buses: `preview(scene)`, `program(scene)`,
  `cut()`, `auto()`, `tbar(0..1)`, `transition(Kind, secs)` (cut, mix, wipes left, right, up,
  down and circle, fade through black), stingers (8 slots), luma wipes, `ftb()`. It also has the
  state with change events (`version()`, `wait_change`, `state_version`, `wait_state_change`,
  `state()` as JSON), the program announced or not (`publish_program`, state `published`;
  `OutputConfig::listed` / `Output::set_listed` for any output), an adjustable multiview (`set_multiview_layout`, `multiview_output`,
  `multiview_jpeg()`), and the program in process (`program_output().tap(…)`).
- **Vesper:** publish the program (`Switcher::publish_program(true)`) once something can be put
  on it; map the engine's state to protocol types and to events. Choose the program format
  as a setting, which needs a restart. Hand the engine the renderer's wgpu device
  (`SwitcherConfig::gpu_device`) so it composites on the GPU without a second device. Pass the
  machine's IDN Node (`node`, `secure`) for encryption and routed sound. Add `Source::Ptz {camera,
  preset}` inputs, which move a camera to its preset when it goes to preview. Add preview and
  multiview outputs, and multiview JPEGs for the UI.

### 3. Scenes, titles and graphics

- **Engine:** scenes of up to 16 layers (`scene_items`; placed, cropped, turned, faded, blended,
  bordered; nesting up to 4 deep), layers shown and hidden with fades
  (`scene_layer_visible`), global layers (`set_global_layer`, for a logo or captions), titles
  (`Source::Title`, `set_title`, fields, clocks, timers, data from CSV, JSON or RSS), filters
  (chroma, colour and luma keys, masks, LUTs, colour correction), slideshows, stills and
  `Source::Feed`, which takes a picture the host renders with no network hop. Also virtual PTZ
  shots (`Source::Virtual`, `virtual_view`), setups saved by name, undo and redo, triggers, and a
  show (cue list).
- **Vesper:** feed Vesper's own screens (lyrics, lower thirds) into Transept as
  `Source::Feed` inputs. Store scenes and titles as Vesper documents, so that settings backups
  and the Codex carry them.

### 4. Streams and recording

- **Engine (feature `ffmpeg`):** RTMP, RTMPS and SRT streams that ride out a bad connection
  (they reconnect, adapt their bit rate down and back up, record what they send, and can stream
  to a backup ingest over another connection). It also has file recordings split by time or
  size, ISO recordings per input (`tap_input`, `iso_add`), multi-track sound
  (`tap_sound_tracks`), pause and resume, and health and alerts per stream. Since v0.4.7-Beta46,
  streams and recordings fall back to the CPU's encoder (OpenH264, else libx264; Kvazaar for
  HEVC, SVT-AV1) where the machine has no GPU encoder for the codec or it won't open (not on a
  machine set to `processor = gpu`); a GPU encoder failing three pictures in a row is replaced by
  the CPU's.
- **CPU encoder on Windows:** the CPU H.264 path needs an FFmpeg built with
  `--enable-libopenh264` (libx264 is GPL and never shipped). The Windows server ships BtbN's
  `win64-lgpl-shared-8.1` build, downloaded and pinned by `packaging/windows/fetch-ffmpeg.sh`
  (not built here); the pinned build's configure line has `--enable-libopenh264`,
  `--enable-libkvazaar` and `--enable-libsvtav1` (checked 2026-12-06), so H.264, HEVC and AV1
  have a CPU path. Keep those flags when moving the pin. On Linux, Ubuntu's FFmpeg decides.
- **Vesper:** turn on the engine's `ffmpeg` feature, which uses the system FFmpeg Vesper
  already links. Keep keys as Vesper keeps its own streaming keys (`machine/`, owner-only, never
  in backups). Decide how this relates to Vesper's existing screen recording and streaming
  (`gateways`).

### 5. Captions

- **Engine:** `caption` / `captions` put a line into the stream's and the recordings' video as
  CEA-608 closed captions (roll-up, cleared after a few quiet seconds). A caption can also be
  shown in the picture as a global title layer.
- **Vesper:** connect Vesper's live captions (`idn-captions`, `captions`) to the engine's
  caption input, so the same transcription feeds the screens and the stream.

### 6. Vertical mix

- **Engine:** `add_mix(name, w, h)` adds up to 4 independent mixes, such as a vertical
  1080 × 1920 one for Shorts. Each mix has its own buses (`mix_program`, `mix_preview`), its own
  transition (no stingers), `mix_cut` / `mix_auto`, and its own network source. Mixes share the
  inputs and scenes and carry the stream's sound. `tap_mix` gives a mix's frames for streaming
  or recording it (`stream_add` with `mix`).
- **Vesper:** let the UI design scenes per mix (vertical framing of the same cameras, often as
  virtual shots), and add streaming targets per mix.

### Also offered, not yet planned

The engine also has these features, which no lane uses yet:

- the stream's sound: from the program, a routed desk mix, an input or a sound card, with gain,
  delay and denoise;
- a monitor with solo and meters;
- desk integration with `idn-mixer`;
- screens and a virtual camera;
- starters;
- Planning Center import into the show.

## Preview video in the app

The Transept app shows Program, Preview and the inputs as real H.264 video that the server
encodes and sends over its WebSocket, aiming at ≤ 200 ms glass to glass on a LAN. Decided by a
throwaway test (V0, 2026-12-06; not in the repository) on Ubuntu 26.04 with WebKitGTK 2.52.6
(the `webkit2gtk-4.1` the Linux app runs on) and GStreamer 1.28, and in Playwright's Chromium
148 headless as a stand-in for WebView2. WebView2 itself couldn't be run (no Windows here).

### What the test found

| | WebKitGTK, plugins base + good only | WebKitGTK + `gstreamer1.0-libav` | Chromium 148 |
|---|---|---|---|
| `VideoDecoder` defined | yes (feature `WebCodecsVideo` on by default) | yes | yes |
| `isConfigSupported` avc1.42E01F / 4D401F / 64001F / 640028 | **no** (no H.264 decoder) | yes | yes |
| … with `prefer-hardware` | no | yes (the hint is ignored: it is the same software decoder) | no (no GPU in headless) |
| VP8 (`vp8`) | yes (libvpx is in plugins-good) | yes | yes |
| Real decode, Annex B, no `description` | — | 90/90 frames, all profiles | 90/90 frames, all profiles |
| Real decode, AVCC + `avcC` `description` | — | 90/90 frames | 90/90 frames |
| MSE `isTypeSupported('video/mp4; codecs="avc1…"')` | no | yes, and fMP4 played | yes, and fMP4 played |
| `RTCPeerConnection` | **undefined** (Ubuntu's WebKitGTK has no WebRTC) | undefined | defined |

Decode latency, `decode()` to the output callback, frames fed at 30 fps (testsrc2, libx264
`zerolatency`, no B-frames, GOP 30; libx264 only made the local test files), median / p95 / max
in ms. WebKitGTK rounds `performance.now()` to whole milliseconds.

| Stream | WebKitGTK + libav (CPU) | Chromium (CPU) |
|---|---|---|
| 1280 × 720 Baseline | 2 / 3 / 7 | 1.5 / 1.8 / 13 |
| 1280 × 720 Main | 3 / 5 / 6 | 2.1 / 2.7 / 4.8 |
| 1280 × 720 High | 3 / 4 / 6 | 2.1 / 2.7 / 3.3 |
| 1920 × 1080 High | 7 / 8 / 13 | 2.9 / 3.7 / 7.5 |
| 2 × 720p Main + 6 × 640 × 360 Main at once | 3–8 / 5–10 / ≤ 34 | 0.7–1.9 / 1–2.6 / ≤ 30 |

All eight streams at once decoded in real time in both. The log's warning that `h264parse`
(plugins-bad) is missing didn't stop decoding.

### Decision

- **Method: WebCodecs.** One `VideoDecoder` per stream, `{codec, optimizeForLatency: true}`,
  `hardwareAcceleration` left at `no-preference` (WebKitGTK ignores it and headless Chromium
  refuses `prefer-hardware`), no `description` (so Annex B). The decoder's output callback keeps
  only the newest `VideoFrame` (closing the one it replaces); `requestAnimationFrame` draws it to
  a canvas (`drawImage`) and closes it. If `decodeQueueSize` passes 2, drop delta frames until the
  next keyframe; on a decoder error, `reset()`, configure again and wait for a keyframe.
- **MSE is not the fallback:** on Linux it needs the same GStreamer decoder as WebCodecs and adds
  buffering (0.5–1 s). **WebRTC is out:** Ubuntu's WebKitGTK has no `RTCPeerConnection`, and it
  would add ICE/DTLS/SRTP to the server for nothing a LAN needs.
- **Secure context:** WebCodecs needs one. The test page ran on `http://localhost`. U1 checks
  early that `isSecureContext && "VideoDecoder" in window` holds in the app on both platforms
  (`tauri://localhost` on Linux, `http(s)://tauri.localhost` on Windows).

### Wire format (for lane SV)

- **Socket:** a second WebSocket on the same port and TLS with the same sign-in,
  `/api/v1/transept/video?token=<key>`, so a 100–200 KB keyframe never queues a cut or an event
  behind it on a weak Wi-Fi link. (Binary messages on `/api/v1/ws` beside the JPEG previews would
  also work; the separate socket keeps head-of-line blocking off the control path.) The client
  sends JSON text messages, the server binary ones.
- **Subscribe:** `{"type":"subscribe","streams":["program","preview","inputs"]}` is answered per
  stream with a text message `{"type":"stream","stream":"program","generation":1,
  "codec":"avc1.4D401F","width":1280,"height":720,"fps":30}`. A new `generation` (format change,
  engine restart) means reconfiguring the decoder. The codec string is `avc1.` plus the SPS's
  bytes 1–3 in hex (profile, constraint flags, level), which the client can also read itself.
- **Binary message:** a 24-byte little-endian header, then one access unit in Annex B (start
  codes), with SPS and PPS before every IDR so any keyframe starts a decoder:

  ```text
  offset  size  field
       0     1  header version (1)
       1     1  stream: 0 program, 1 preview, 2 inputs
       2     1  flags: bit 0 keyframe (IDR), bit 1 discontinuity (frames were dropped before this one)
       3     1  reserved (0)
       4     4  generation, u32
       8     8  frame sequence, u64 (grows by 1 per encoded frame of the stream)
      16     8  the engine's frame time in µs, u64 (for a latency readout)
      24     …  access unit, Annex B
  ```

- **Encoding:** H.264 Main, **no B-frames** (they add reorder delay), low-latency tuning, a steady
  bit rate (about 3–4 Mb/s for 720p30). Program and Preview at the engine's format (1280 × 720 at
  30 fps today); 1080p decodes fine too (7 ms on the CPU in WebKitGTK). GOP 2 s, plus an IDR forced
  on the next frame when a client joins or is resumed after a drop (at most one per 250 ms), so
  joining shows a picture within a frame or two. One encode per stream is shared by every
  subscriber, as for the JPEG previews; nothing is encoded while nobody subscribes.
- **Inputs strip:** one stream of the engine's multiview (`multiview_output`), which the client
  crops into tiles, rather than one encode per input. Per-input 640 × 360 streams decode fine too
  (above) if the strip needs them later.
- **Slow clients:** when a client's send queue holds more than about 3 frames of a stream, the
  server drops that stream's frames for it until the next keyframe, which carries the
  discontinuity flag. The queue never grows.
- **Budget:** composite (≤ 33 ms) + encode with low-latency settings (one frame on the CPU, less
  on a GPU) + LAN (< 5 ms) + decode (2–8 ms measured) + the next vsync (≤ 17 ms) ≈ 60–100 ms on top
  of the camera's own delay, inside the 200 ms aim. Not measured end to end here.

### Packages

- **Linux (`.deb`):** besides Tauri's `libwebkit2gtk-4.1-0` and `libgtk-3-0`, **Depends:**
  `gstreamer1.0-plugins-base`, `gstreamer1.0-plugins-good`, `gstreamer1.0-libav` (the H.264
  decoder `avdec_h264`, from Ubuntu's universe; it uses the system's `libavcodec`). **Recommends:**
  `gstreamer1.0-plugins-bad` (`h264parse`, and the `va` plugin for VA-API hardware decoding,
  not tested here). The test passed with exactly `gstreamer1.0-libav` added to base + good.
- **Windows:** nothing extra; the Evergreen WebView2 runtime decodes H.264 through Media
  Foundation, with the GPU where there is one. Unverified here. Windows N editions without the
  Media Feature Pack may lack H.264: the app checks.

### Fallback

At start the app calls `VideoDecoder.isConfigSupported` for the stream's codec. If it says no,
each video panel shows why (on Linux: "Install gstreamer1.0-libav for live video") and falls back
to JPEG pictures at ≤ 15 fps through the existing live preview path (`subscribePreview`-style
binary JPEGs, or the engine's `multiview_jpeg()`), which needs no decoder. VP8 would decode with
plugins-good alone, but a second encoder on the server for that case isn't worth it.
