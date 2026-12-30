<script lang="ts">
  // The Switcher page, laid out as the owner's canvas (TranseptMain) has it: Rundown / Scenes
  // over Layers on the left; Preview (with the transition bar) and Program as live video in
  // the centre; under them the stream mix, the cameras and Stream & record.
  // Keys: Space cuts, Enter takes, 1–9 put scene N on preview, Page Down / Page Up step the active
  // rundown (never while typing in a field).
  import { onMount } from "svelte";
  import AlertTriangle from "lucide-svelte/icons/triangle-alert";
  import Info from "lucide-svelte/icons/info";
  import * as act from "./actions";
  import { session } from "./session.svelte";
  import { canOperate, isTyping, keyAction, sceneCamera, sceneName } from "./switcher";
  import { rundownKey } from "./rundown";
  import * as run from "./rundownActions";
  import { cantSwitch } from "./logic";
  import { VideoClient } from "./videoClient.svelte";
  import { idnBackend } from "./mediaBackend";
  import { withSession } from "./video";
  import { SESSION_HEADER } from "@vesper/client";
  import CamerasPanel from "./CamerasPanel.svelte";
  import CaptionsControl from "./CaptionsControl.svelte";
  import { programNote, programOverlay } from "./captions";
  import LeftColumn from "./LeftColumn.svelte";
  import TransitionBar from "./TransitionBar.svelte";
  import VideoPanel from "./VideoPanel.svelte";
  import VerticalPair from "./VerticalPair.svelte";
  import { verticalOn } from "./vertical";
  import StreamMix from "./StreamMix.svelte";
  import Splitter from "@vesper/ui/Splitter.svelte";
  import { clampMix, storedMix } from "./bottomLayout";
  import { STORAGE_PREFIX } from "./config";
  import StreamPanel from "./StreamPanel.svelte";

  let { problem, starting }: { problem: string | null; starting: boolean } = $props();

  let t = $derived(session.transept);
  let scenes = $derived(t?.scenes ?? []);
  let cameras = $derived(t?.cameras ?? []);
  let sw = $derived(t?.switcher);
  let enabled = $derived(canOperate(session.role));
  let hasVideo = $derived(session.server?.capabilities.includes("transeptVideo") ?? false);

  let video = $state.raw<VideoClient | null>(null);

  // The bottom row's divider: the stream mix strip's width, kept per PC (null: the default).
  const MIX_KEY = `${STORAGE_PREFIX}mixWidth`;
  let mixKept = $state<number | null>(readMix());
  let rowW = $state(0);
  let mixW = $state(0);
  let streamW = $state(0);
  let mixPx = $derived(mixKept === null || !rowW ? null : clampMix(mixKept, rowW, streamW));

  function readMix(): number | null {
    try {
      return storedMix(localStorage.getItem(MIX_KEY));
    } catch {
      return null;
    }
  }

  function setMix(v: number) {
    mixKept = v < 0 ? null : clampMix(v, rowW, streamW);
    try {
      if (mixKept === null) localStorage.removeItem(MIX_KEY);
      else localStorage.setItem(MIX_KEY, String(mixKept));
    } catch {
      /* private mode: not kept */
    }
  }

  onMount(() => {
    const conn = session.conn;
    if (!conn || !session.server?.capabilities.includes("transeptVideo")) return;
    // The key and, signed in, the session in the query: read again at each (re)connect.
    const url = () => withSession(conn.rest.url("/transept/video", {}, true), conn.rest.sessionHeader()[SESSION_HEADER]);
    // `inputs` (the multiview) for the scene list's thumbnails.
    const c = new VideoClient(url, ["program", "preview", "inputs"], idnBackend(session.server?.capabilities));
    video = c;
    c.start();
    return () => c.stop();
  });

  // The server closes the video for a lost role (sign-out, set to viewer): open it again when
  // this window may operate again.
  $effect(() => {
    if (canOperate(session.role)) video?.resume();
  });

  function cameraSub(sceneId: string | undefined): string {
    const cam = sceneCamera(
      scenes.find((s) => s.id === sceneId),
      cameras,
    );
    return cam ? (cam.source ?? "No picture source") : "";
  }

  function onkey(e: KeyboardEvent) {
    if (e.defaultPrevented || !enabled || !sw) return;
    const el = (e.target instanceof Element ? e.target : document.activeElement) as HTMLElement | null;
    const a = keyAction({
      key: e.key,
      tag: el?.tagName ?? "BODY",
      type: el instanceof HTMLInputElement ? el.type : undefined,
      editable: el?.isContentEditable ?? false,
      ctrl: e.ctrlKey,
      alt: e.altKey,
      meta: e.metaKey,
      repeat: e.repeat,
      inDialog: !!document.querySelector('[role="dialog"][aria-modal="true"]'),
    });
    if (!a) {
      // The rundown's steps (Page Down / Page Up; ↓ / ↑ in its list) while one is active.
      if (!t?.rundown?.rundown) return;
      const k = rundownKey({
        key: e.key,
        typing: isTyping({ tag: el?.tagName ?? "BODY", type: el instanceof HTMLInputElement ? el.type : undefined, editable: el?.isContentEditable ?? false }),
        inList: !!el?.closest('[data-testid="rundown-items"]'),
        ctrl: e.ctrlKey,
        alt: e.altKey,
        meta: e.metaKey,
        shift: e.shiftKey,
        inDialog: !!document.querySelector('[role="dialog"][aria-modal="true"]'),
      });
      if (!k) return;
      e.preventDefault();
      void (k === "next" ? run.next() : run.previous());
      return;
    }
    // A focused button must not also be pressed by the same Space or Enter.
    e.preventDefault();
    if (a.kind === "cut") void act.cut();
    else if (a.kind === "take") void act.take();
    else {
      const sc = scenes[a.index];
      if (sc) void act.toPreview(sc.id);
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="switcher" data-testid="switcher">
  {#if problem}
    <div class="problem" role="alert"><AlertTriangle size={16} aria-hidden="true" /> The switcher engine isn't running: {problem}</div>
  {/if}
  {#if starting}
    <div class="note" role="status" data-testid="switcher-starting"><Info size={16} aria-hidden="true" /> The switcher is starting. The buttons work again in a moment.</div>
  {/if}
  {#if t?.waitingForNode}
    <div class="note" role="status" data-testid="waiting-for-node">
      <Info size={16} aria-hidden="true" /> The program isn't on the network yet: this server's IDN Node isn't running, and nothing is sent unencrypted instead. It opens by itself once the Node runs. Recordings and streams work.
    </div>
  {/if}
  {#if video?.note}
    <div class="note" role="status" data-testid="video-note"><Info size={16} aria-hidden="true" /> {video.note}</div>
  {/if}
  <div class="grid">
    <LeftColumn {scenes} {cameras} {sw} {enabled} why={cantSwitch(t)} rundowns={t?.rundowns ?? []} rundown={t?.rundown ?? {}} client={video} />
    <div class="centre">
      <div class="monitors" class:dual={verticalOn(t)}>
        <VideoPanel
          client={video}
          stream="preview"
          tag="PREVIEW"
          name={sceneName(scenes, sw?.preview)}
          sub={cameraSub(sw?.preview)}
          unavailable={hasVideo ? null : "This server sends no video: update it for live Preview and Program."}
        >
          <TransitionBar {sw} {enabled} why={cantSwitch(t)} />
        </VideoPanel>
        <VideoPanel
          client={video}
          stream="program"
          tag="PROGRAM"
          name={sceneName(scenes, sw?.program)}
          sub={sw?.inTransition ? `Transition ${Math.round((sw.position ?? 0) * 100)}%` : cameraSub(sw?.program)}
          faded={sw?.ftb ?? false}
          fadeLevel={sw?.ftbLevel ?? 0}
          unavailable={hasVideo ? null : "This server sends no video."}
          note={programNote(t?.captions)}
        >
          {#snippet overlay()}
            {@const cc = programOverlay(t?.captions)}
            {#if cc.length}
              <div class="cc" aria-label="Closed captions going out" data-testid="program-cc">
                {#each cc as l, i (i)}<span>{l}</span>{/each}
              </div>
            {/if}
          {/snippet}
          <CaptionsControl captions={t?.captions} running={t?.running ?? false} />
        </VideoPanel>
        {#if t && verticalOn(t)}
          {#key t.vertical.mode}
            <VerticalPair vertical={t.vertical} {scenes} mainPreview={sw?.preview} {enabled} {hasVideo} />
          {/key}
        {/if}
      </div>
      <div class="bottom" class:sized={mixPx !== null} style:--mix-w={mixPx !== null ? `${mixPx}px` : null} bind:clientWidth={rowW}>
        <div class="mixcell" bind:clientWidth={mixW}>
          <StreamMix mix={t?.streamMix} {enabled} />
        </div>
        <Splitter
          dir="col"
          label="Resize the stream mix"
          value={mixPx ?? mixW}
          min={clampMix(0, rowW, streamW)}
          max={clampMix(1e6, rowW, streamW)}
          defaultValue={-1}
          onchange={setMix}
        />
        <aside class="tools" aria-label="Cameras">
          <CamerasPanel {cameras} {enabled} />
        </aside>
        <aside class="tools" bind:clientWidth={streamW}>
          <StreamPanel {enabled} />
        </aside>
      </div>
    </div>
  </div>
</div>

<style>
  .switcher {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .problem,
  .note {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
  }
  .problem {
    background: var(--danger-soft);
    border-bottom: 1px solid var(--danger);
  }
  .note {
    background: var(--surface-raised);
    border-bottom: 1px solid var(--line);
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  /* The closed captions going out, as a player draws CEA-608 (the design's captions box). */
  .cc {
    position: absolute;
    left: 18%;
    right: 18%;
    bottom: 8%;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    pointer-events: none;
  }
  .cc span {
    max-width: 100%;
    padding: 0.2em 0.6em;
    background: rgba(0, 0, 0, 0.78);
    color: #fff;
    font-family: var(--mono);
    font-size: max(11px, 1.5cqw);
    line-height: 1.3;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .grid {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: clamp(240px, 18vw, 340px) minmax(0, 1fr);
  }
  .centre {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .monitors {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
  }
  .monitors.dual {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) clamp(168px, 13vw, 280px);
  }
  .monitors > :global(.monitor.preview) {
    border-right: 1px solid var(--line);
  }
  .bottom {
    flex: none;
    height: clamp(300px, 40vh, 400px);
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto clamp(420px, 30vw, 540px) clamp(360px, 23vw, 440px);
    border-top: 1px solid var(--line);
    background: var(--surface-sunk);
  }
  /* Set with the divider: the strip as wide as dragged, the cameras panel takes the rest. */
  .bottom.sized {
    grid-template-columns: var(--mix-w) auto minmax(380px, 1fr) clamp(360px, 23vw, 440px);
  }
  .mixcell {
    display: grid;
    min-width: 0;
    min-height: 0;
  }
  .tools {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    background: var(--surface-panel);
    border-left: 1px solid var(--line);
  }
</style>
